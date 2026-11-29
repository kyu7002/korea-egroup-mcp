use crate::security::{SecretString, redact_secrets};
use std::error::Error as StdError;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, EgroupError>;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EgroupError {
    #[error("missing required API key; set one of environment variables: {}", .env_vars.join(", "))]
    MissingApiKey { env_vars: &'static [&'static str] },

    #[error("invalid input for '{field}': {reason}")]
    InvalidInput { field: String, reason: String },

    #[error("disallowed endpoint host: '{host}'")]
    DisallowedHost { host: String },

    #[error("HTTP redirect blocked by security policy")]
    RedirectBlocked,

    #[error("insecure URL scheme: HTTPS is required")]
    InsecureScheme,

    #[error("HTTP authentication/authorization denied (status {status}): {detail}")]
    HttpAuthDenied { status: u16, detail: String },

    #[error(
        "gateway XML error ({err_msg}, reason_code={}): {}",
        .reason_code.as_deref().unwrap_or("none"),
        .return_auth_msg.as_deref().unwrap_or("no message")
    )]
    GatewayXmlError {
        err_msg: String,
        return_auth_msg: Option<String>,
        reason_code: Option<String>,
    },

    #[error("service XML error (resultCode={result_code}): {result_msg}")]
    ServiceXmlError {
        result_code: String,
        result_msg: String,
    },

    #[error("XML parse error: {0}")]
    XmlParse(String),

    #[error("response body exceeds maximum allowed size ({actual} bytes > {limit} bytes)")]
    ResponseTooLarge { limit: usize, actual: usize },

    #[error("pagination anomaly: {reason}")]
    PaginationAnomaly { reason: String },

    #[error("request budget exceeded: {kind}")]
    BudgetExceeded { kind: String },

    #[error("unsafe path rejected: {path}")]
    PathViolation { path: String },

    #[error("ZIP safety limit exceeded: {reason}")]
    ZipLimitExceeded { reason: String },

    #[error("network error: {0}")]
    Network(String),
}

impl EgroupError {
    /// Converts a `reqwest::Error` into `EgroupError` after stripping any embedded URL,
    /// preserving bounded transport source-chain classification, and applying secret redaction.
    pub fn from_reqwest(err: reqwest::Error, secrets: &[&SecretString]) -> Self {
        if err.is_redirect() {
            return Self::RedirectBlocked;
        }
        let category = classify_reqwest_error(&err);
        let sanitized = err.without_url();
        let formatted = format_sanitized_error_chain(&sanitized, Some(category), secrets);
        Self::Network(formatted)
    }
}

const MAX_ERROR_CHAIN_DEPTH: usize = 8;
const MAX_NETWORK_ERROR_CHARS: usize = 512;

fn classify_reqwest_error(err: &reqwest::Error) -> &'static str {
    if err.is_timeout() {
        "timeout"
    } else if err.is_dns() {
        "dns"
    } else if err.is_connect() {
        "connect"
    } else if err.is_body() {
        "body"
    } else if err.is_decode() {
        "decode"
    } else if err.is_builder() {
        "builder"
    } else if err.is_request() {
        "request"
    } else {
        "transport"
    }
}

pub(crate) fn format_sanitized_error_chain(
    err: &(dyn StdError + 'static),
    category: Option<&str>,
    secrets: &[&SecretString],
) -> String {
    let mut segments: Vec<String> = Vec::new();
    let mut cur: Option<&(dyn StdError + 'static)> = Some(err);

    for _ in 0..MAX_ERROR_CHAIN_DEPTH {
        let Some(node) = cur else {
            break;
        };
        let cleaned = sanitize_error_segment(&node.to_string(), secrets);
        let trimmed = cleaned.trim();
        if !trimmed.is_empty()
            && segments
                .last()
                .is_none_or(|prev| !prev.eq_ignore_ascii_case(trimmed))
        {
            segments.push(trimmed.to_string());
        }
        cur = node.source();
    }

    let head = match (segments.first(), category) {
        (Some(first), Some(cat)) => format!("{first} [{cat}]"),
        (Some(first), None) => first.clone(),
        (None, Some(cat)) => format!("transport error [{cat}]"),
        (None, None) => "transport error".to_string(),
    };

    let mut combined = head;
    for seg in segments.iter().skip(1) {
        combined.push_str(": ");
        combined.push_str(seg);
    }

    let final_redacted = redact_secrets(&combined, secrets);
    truncate_error_chars(&final_redacted, MAX_NETWORK_ERROR_CHARS)
}

fn sanitize_error_segment(raw: &str, secrets: &[&SecretString]) -> String {
    let redacted = redact_secrets(raw, secrets);
    let without_urls = strip_http_urls(&redacted);
    let without_sensitive_keys = strip_sensitive_param_labels(&without_urls);
    redact_secrets(&without_sensitive_keys, secrets)
}

fn strip_http_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let rest = &input[cursor..];
        let next_http = find_ascii_ci(rest, "http://");
        let next_https = find_ascii_ci(rest, "https://");
        let next_idx = match (next_http, next_https) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };

        let Some(rel_start) = next_idx else {
            out.push_str(rest);
            break;
        };

        let url_start = cursor + rel_start;
        out.push_str(&input[cursor..url_start]);
        out.push_str("[URL_STRIPPED]");

        let url_rest = &input[url_start..];
        let url_len = scan_url_span_len(url_rest);
        cursor = url_start + url_len;
    }

    out
}

fn scan_url_span_len(url_rest: &str) -> usize {
    let mut pos = 0usize;
    while pos < url_rest.len() {
        let rem = &url_rest[pos..];
        if rem.starts_with("[REDACTED]") {
            pos += "[REDACTED]".len();
            continue;
        }
        let Some(ch) = rem.chars().next() else {
            break;
        };
        if ch.is_whitespace() || matches!(ch, ')' | ']' | '}' | '"' | '\'' | '>' | ',') {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn strip_sensitive_param_labels(input: &str) -> String {
    const SENSITIVE_LABELS: &[&str] = &["servicekey=[REDACTED]", "crtfc_key=[REDACTED]"];
    let mut out = input.to_string();
    for label in SENSITIVE_LABELS {
        let mut cursor = 0usize;
        while let Some(rel) = find_ascii_ci(&out[cursor..], label) {
            let start = cursor + rel;
            let end = start + label.len();
            out.replace_range(start..end, "[REDACTED]");
            cursor = start + "[REDACTED]".len();
        }
    }
    out
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&idx| {
        haystack.is_char_boundary(idx)
            && haystack.is_char_boundary(idx + n.len())
            && h[idx..idx + n.len()].eq_ignore_ascii_case(n)
    })
}

fn truncate_error_chars(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", &input[..idx]),
        None => input.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt;

    #[derive(Debug)]
    struct DummyError {
        msg: String,
        source: Option<Box<dyn StdError + Send + Sync + 'static>>,
    }

    impl fmt::Display for DummyError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.msg)
        }
    }

    impl StdError for DummyError {
        fn source(&self) -> Option<&(dyn StdError + 'static)> {
            self.source
                .as_deref()
                .map(|e| e as &(dyn StdError + 'static))
        }
    }

    #[test]
    fn sanitized_error_chain_preserves_tls_cause_and_strips_urls_and_secrets() {
        let dart_secret = SecretString::new("DART_SYNTH_KEY_0123456789ABCDEF01234567").unwrap();
        let ftc_secret = SecretString::new("FTC_SYNTH+KEY/abc==").unwrap();

        let leaf = DummyError {
            msg: "received fatal alert: HandshakeFailure while calling https://opendart.fss.or.kr/api/company.json?crtfc_key=DART_SYNTH_KEY_0123456789ABCDEF01234567&corp_code=00000001".to_string(),
            source: None,
        };
        let mid = DummyError {
            msg: "client error (Connect) on /1130000/publicYmList/publicYmListApi?ServiceKey=FTC_SYNTH%2BKEY%2Fabc%3D%3D&pageNo=1".to_string(),
            source: Some(Box::new(leaf)),
        };
        let top = DummyError {
            msg: "error sending request".to_string(),
            source: Some(Box::new(mid)),
        };

        let formatted =
            format_sanitized_error_chain(&top, Some("connect"), &[&dart_secret, &ftc_secret]);

        assert!(formatted.contains("error sending request [connect]"));
        assert!(formatted.contains("client error (Connect)"));
        assert!(formatted.contains("HandshakeFailure"));
        assert!(!formatted.contains("opendart.fss.or.kr"));
        assert!(!formatted.contains("DART_SYNTH_KEY_0123456789ABCDEF01234567"));
        assert!(!formatted.contains("FTC_SYNTH+KEY/abc=="));
        assert!(!formatted.contains("FTC_SYNTH%2BKEY%2Fabc%3D%3D"));
        assert!(!formatted.to_ascii_lowercase().contains("servicekey="));
        assert!(!formatted.to_ascii_lowercase().contains("crtfc_key="));
    }

    #[test]
    fn sanitized_error_chain_deduplicates_adjacent_and_bounds_depth() {
        let mut cur: Box<dyn StdError + Send + Sync + 'static> = Box::new(DummyError {
            msg: "deepest leaf cause".to_string(),
            source: None,
        });
        for i in (0..12).rev() {
            let msg = if i % 2 == 0 {
                format!("layer-{i}")
            } else {
                format!("layer-{}", i - 1)
            };
            cur = Box::new(DummyError {
                msg,
                source: Some(cur),
            });
        }

        let formatted = format_sanitized_error_chain(cur.as_ref(), Some("transport"), &[]);
        assert!(formatted.starts_with("layer-0 [transport]"));
        assert!(!formatted.contains("layer-0 [transport]: layer-0"));
        assert!(!formatted.contains("deepest leaf cause"));
    }
}
