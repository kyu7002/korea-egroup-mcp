use crate::error::{EgroupError, Result};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Component, Path, PathBuf, Prefix};
use url::{Host, Url};
use zeroize::Zeroize;

pub const FTC_API_KEY_ENV_VARS: &[&str] = &["EGROUP_API_KEY", "DATA_GO_KR_API_KEY"];
pub const OPENDART_API_KEY_ENV_VARS: &[&str] = &["DART_API_KEY", "OPENDART_API_KEY"];
pub const FTC_ALLOWED_HOSTS: &[&str] = &["apis.data.go.kr"];
pub const OPENDART_ALLOWED_HOSTS: &[&str] = &["opendart.fss.or.kr"];

const REDACTED_PLACEHOLDER: &str = "[REDACTED]";
const RFC3986_UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Wrapper around sensitive API credentials that masks all `Debug`/`Display` output,
/// omits `Serialize`/`Deserialize`, and zeroizes its backing buffer on drop.
#[derive(Clone)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(raw: impl Into<String>) -> Result<Self> {
        let raw_string = raw.into();
        if raw_string
            .bytes()
            .any(|b| b == 0 || b == b'\r' || b == b'\n')
        {
            return Err(EgroupError::InvalidInput {
                field: "api_key".to_string(),
                reason: "API key contains forbidden control characters".to_string(),
            });
        }
        let trimmed = raw_string.trim().to_string();
        if trimmed.is_empty() {
            return Err(EgroupError::InvalidInput {
                field: "api_key".to_string(),
                reason: "API key must not be empty".to_string(),
            });
        }
        Ok(Self(trimmed))
    }

    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED_PLACEHOLDER)
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED_PLACEHOLDER)
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Loads the FTC API key from `EGROUP_API_KEY` or `DATA_GO_KR_API_KEY`.
pub fn load_ftc_api_key() -> Result<SecretString> {
    load_ftc_api_key_with(|name| std::env::var(name).ok())
}

/// Thread-safe helper for loading the FTC API key using a custom lookup function.
pub fn load_ftc_api_key_with<F>(mut lookup: F) -> Result<SecretString>
where
    F: FnMut(&str) -> Option<String>,
{
    for &env_name in FTC_API_KEY_ENV_VARS {
        if let Some(val) = lookup(env_name) {
            if val.bytes().any(|b| b == 0 || b == b'\r' || b == b'\n') {
                return Err(EgroupError::InvalidInput {
                    field: env_name.to_string(),
                    reason: "API key contains forbidden control characters".to_string(),
                });
            }
            if !val.trim().is_empty() {
                return SecretString::new(val);
            }
        }
    }
    Err(EgroupError::MissingApiKey {
        env_vars: FTC_API_KEY_ENV_VARS,
    })
}

/// Loads the optional OpenDART API key from `DART_API_KEY` or `OPENDART_API_KEY`.
pub fn load_opendart_api_key() -> Result<Option<SecretString>> {
    load_opendart_api_key_with(|name| std::env::var(name).ok())
}

/// Thread-safe helper for loading the optional OpenDART API key using a custom lookup function.
pub fn load_opendart_api_key_with<F>(mut lookup: F) -> Result<Option<SecretString>>
where
    F: FnMut(&str) -> Option<String>,
{
    for &env_name in OPENDART_API_KEY_ENV_VARS {
        if let Some(val) = lookup(env_name) {
            if val.bytes().any(|b| b == 0 || b == b'\r' || b == b'\n') {
                return Err(EgroupError::InvalidInput {
                    field: env_name.to_string(),
                    reason: "API key contains forbidden control characters".to_string(),
                });
            }
            if !val.trim().is_empty() {
                return SecretString::new(val).map(Some);
            }
        }
    }
    Ok(None)
}

/// Two-pass secret redaction:
/// 1. Strips values of `serviceKey=`, `ServiceKey=`, and `crtfc_key=` query parameters
///    while preserving parameter names.
/// 2. Strips any raw, percent-encoded, or form-urlencoded occurrences of `secrets`
///    in unprotected text segments (longest match first, single-pass).
pub fn redact_secrets(input: &str, secrets: &[&SecretString]) -> String {
    let variants = build_secret_variants(secrets);
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let is_boundary = i == 0 || is_query_param_boundary(bytes[i - 1]);
        if is_boundary && let Some(key_len) = match_sensitive_param_key(&bytes[i..]) {
            let eq_end = i + key_len;
            let mut val_end = eq_end;
            if input[eq_end..].starts_with(REDACTED_PLACEHOLDER) {
                val_end = eq_end + REDACTED_PLACEHOLDER.len();
            } else if let Some(matched) = variants
                .iter()
                .find(|v| starts_with_percent_hex_ci(&input[eq_end..], v.as_str()))
            {
                val_end = eq_end + matched.len();
            }
            while val_end < bytes.len() && !is_query_value_delimiter(bytes[val_end]) {
                val_end += 1;
            }

            if cursor < i {
                redact_variants_into(&input[cursor..i], &variants, &mut out);
            }
            out.push_str(&input[i..eq_end]);
            out.push_str(REDACTED_PLACEHOLDER);

            cursor = val_end;
            i = val_end;
            continue;
        }
        i += 1;
    }

    if cursor < input.len() {
        redact_variants_into(&input[cursor..], &variants, &mut out);
    }

    out
}

/// Recursively redacts secrets inside JSON `String` leaf values without altering
/// JSON syntax, object keys, numbers, booleans, or `null`.
pub fn redact_json_value(value: &mut serde_json::Value, secrets: &[&SecretString]) {
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {}
        serde_json::Value::String(s) => {
            *s = redact_secrets(s, secrets);
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_json_value(item, secrets);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values_mut() {
                redact_json_value(val, secrets);
            }
        }
    }
}

fn is_query_param_boundary(b: u8) -> bool {
    matches!(
        b,
        b'?' | b'&'
            | b'#'
            | b';'
            | b':'
            | b'='
            | b' '
            | b'\t'
            | b'\r'
            | b'\n'
            | b'"'
            | b'\''
            | b'('
            | b'['
            | b'{'
            | b','
    )
}

fn is_query_value_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'&' | b'#'
            | b' '
            | b'\t'
            | b'\r'
            | b'\n'
            | b'"'
            | b'\''
            | b')'
            | b']'
            | b'}'
            | b'>'
            | b','
            | b';'
    )
}

fn match_sensitive_param_key(slice: &[u8]) -> Option<usize> {
    const PREFIXES: &[&[u8]] = &[b"servicekey=", b"crtfc_key="];
    for prefix in PREFIXES {
        if slice.len() >= prefix.len() && slice[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return Some(prefix.len());
        }
    }
    None
}

fn insert_percent_case_variants(unique: &mut BTreeSet<String>, encoded: String) {
    unique.insert(lowercase_percent_escapes(&encoded));
    unique.insert(uppercase_percent_escapes(&encoded));
    unique.insert(encoded);
}

fn insert_encoded_forms_for(unique: &mut BTreeSet<String>, value: &str) {
    unique.insert(value.to_string());
    insert_percent_case_variants(unique, value.to_string());

    let pct = utf8_percent_encode(value, NON_ALPHANUMERIC).to_string();
    let rfc3986 = utf8_percent_encode(value, RFC3986_UNRESERVED).to_string();

    for single in [&pct, &rfc3986] {
        let lower = lowercase_percent_escapes(single);
        let upper = uppercase_percent_escapes(single);
        unique.insert(lower.clone());
        unique.insert(upper.clone());
        unique.insert((*single).clone());

        for source in [single.as_str(), lower.as_str(), upper.as_str()] {
            let double_pct = utf8_percent_encode(source, NON_ALPHANUMERIC).to_string();
            if double_pct != source {
                insert_percent_case_variants(unique, double_pct);
            }
            let double_rfc = utf8_percent_encode(source, RFC3986_UNRESERVED).to_string();
            if double_rfc != source {
                insert_percent_case_variants(unique, double_rfc);
            }
        }
    }

    let form: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
    insert_percent_case_variants(unique, form);

    if let Ok(mut probe) = Url::parse("https://example.invalid/") {
        probe.query_pairs_mut().append_pair("k", value);
        if let Some(q) = probe.query()
            && let Some(encoded_val) = q.strip_prefix("k=")
        {
            insert_percent_case_variants(unique, encoded_val.to_string());
        }
    }
}

fn build_secret_variants(secrets: &[&SecretString]) -> Vec<String> {
    let mut unique = BTreeSet::new();
    for secret in secrets {
        let raw = secret.expose_secret();
        if raw.is_empty() {
            continue;
        }
        insert_encoded_forms_for(&mut unique, raw);

        if raw.contains('%')
            && let Ok(decoded) = percent_encoding::percent_decode_str(raw).decode_utf8()
        {
            let decoded_str = decoded.as_ref();
            if !decoded_str.is_empty() && decoded_str != raw {
                insert_encoded_forms_for(&mut unique, decoded_str);
            }
        }
    }

    let mut variants: Vec<String> = unique.into_iter().filter(|s| !s.is_empty()).collect();
    variants.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    variants
}

fn lowercase_percent_escapes(input: &str) -> String {
    transform_percent_escapes(input, |b| b.to_ascii_lowercase())
}

fn uppercase_percent_escapes(input: &str) -> String {
    transform_percent_escapes(input, |b| b.to_ascii_uppercase())
}

fn transform_percent_escapes(input: &str, f: fn(u8) -> u8) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(f(bytes[i + 1]) as char);
            out.push(f(bytes[i + 2]) as char);
            i += 3;
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn starts_with_percent_hex_ci(rest: &str, variant: &str) -> bool {
    let rb = rest.as_bytes();
    let vb = variant.as_bytes();
    if rb.len() < vb.len() || !rest.is_char_boundary(vb.len()) {
        return false;
    }
    if !vb.contains(&b'%') {
        return rest.starts_with(variant);
    }

    let mut i = 0usize;
    while i < vb.len() {
        if vb[i] == b'%'
            && i + 2 < vb.len()
            && vb[i + 1].is_ascii_hexdigit()
            && vb[i + 2].is_ascii_hexdigit()
        {
            if rb[i] != b'%'
                || !rb[i + 1].eq_ignore_ascii_case(&vb[i + 1])
                || !rb[i + 2].eq_ignore_ascii_case(&vb[i + 2])
            {
                return false;
            }
            i += 3;
        } else {
            if rb[i] != vb[i] {
                return false;
            }
            i += 1;
        }
    }
    true
}

fn redact_variants_into(slice: &str, variants: &[String], out: &mut String) {
    if variants.is_empty() {
        out.push_str(slice);
        return;
    }

    let mut pos = 0usize;
    while pos < slice.len() {
        let rest = &slice[pos..];
        if rest.starts_with(REDACTED_PLACEHOLDER)
            && !variants.iter().any(|v| {
                v.len() > REDACTED_PLACEHOLDER.len() && starts_with_percent_hex_ci(rest, v.as_str())
            })
        {
            out.push_str(REDACTED_PLACEHOLDER);
            pos += REDACTED_PLACEHOLDER.len();
        } else if let Some(matched) = variants
            .iter()
            .find(|v| starts_with_percent_hex_ci(rest, v.as_str()))
        {
            out.push_str(REDACTED_PLACEHOLDER);
            pos += matched.len();
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
}

/// Validates that `candidate` resolves safely within `root`, blocking path traversal,
/// NUL bytes, UNC/device prefixes, Windows Alternate Data Streams, and escaping or dangling symlinks.
pub fn validate_safe_path(root: &Path, candidate: &Path) -> Result<PathBuf> {
    if root.as_os_str().as_encoded_bytes().contains(&0)
        || candidate.as_os_str().as_encoded_bytes().contains(&0)
        || candidate.as_os_str().is_empty()
        || candidate.to_string_lossy().trim().is_empty()
    {
        return Err(path_violation(candidate));
    }

    let mut normal_segments: Vec<OsString> = Vec::new();
    let mut prefix_component: Option<OsString> = None;
    let mut has_root_dir = false;
    let is_abs = candidate.is_absolute();

    for comp in candidate.components() {
        match comp {
            Component::ParentDir => return Err(path_violation(candidate)),
            Component::CurDir => {}
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::UNC(..)
                | Prefix::VerbatimUNC(..)
                | Prefix::DeviceNS(..)
                | Prefix::Verbatim(..) => {
                    return Err(path_violation(candidate));
                }
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {
                    if !is_abs {
                        return Err(path_violation(candidate));
                    }
                    prefix_component = Some(prefix.as_os_str().to_os_string());
                }
            },
            Component::RootDir => {
                if !is_abs {
                    return Err(path_violation(candidate));
                }
                has_root_dir = true;
            }
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if seg == ".." || s.contains(':') || s.contains('\\') {
                    return Err(path_violation(candidate));
                }
                normal_segments.push(seg.to_os_string());
            }
        }
    }

    let canonical_root = std::fs::canonicalize(root).map_err(|_| path_violation(candidate))?;

    let mut joined = PathBuf::new();
    if is_abs {
        if let Some(p) = prefix_component {
            joined.push(p);
        }
        if has_root_dir {
            joined.push(std::path::MAIN_SEPARATOR_STR);
        }
    } else {
        joined.push(&canonical_root);
    }
    for seg in &normal_segments {
        joined.push(seg);
    }

    let mut cur = joined;
    let mut tail: Vec<OsString> = Vec::new();

    let canonical_ancestor = loop {
        match std::fs::symlink_metadata(&cur) {
            Ok(_) => {
                let resolved =
                    std::fs::canonicalize(&cur).map_err(|_| path_violation(candidate))?;
                if !resolved.starts_with(&canonical_root) {
                    return Err(path_violation(candidate));
                }
                break resolved;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                let Some(name) = cur.file_name() else {
                    return Err(path_violation(candidate));
                };
                tail.push(name.to_os_string());
                if !cur.pop() {
                    return Err(path_violation(candidate));
                }
            }
            Err(_) => return Err(path_violation(candidate)),
        }
    };

    if !tail.is_empty() && !canonical_ancestor.is_dir() {
        return Err(path_violation(candidate));
    }

    let mut final_path = canonical_ancestor;
    for seg in tail.iter().rev() {
        final_path.push(seg);
    }

    if !final_path.starts_with(&canonical_root) {
        return Err(path_violation(candidate));
    }

    Ok(final_path)
}

fn path_violation(path: &Path) -> EgroupError {
    EgroupError::PathViolation {
        path: path.to_string_lossy().escape_default().to_string(),
    }
}

/// Validates an outbound HTTP/HTTPS endpoint URL against scheme, userinfo, port, and host allowlists.
///
/// In production (`allow_http_loopback_for_tests == false`), only `https://` on port 443 (or default)
/// targeting an exact entry in `allowed_hosts` is permitted.
pub fn validate_endpoint_url(
    url: &Url,
    allowed_hosts: &[&str],
    allow_http_loopback_for_tests: bool,
) -> Result<()> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(EgroupError::DisallowedHost {
            host: url.host_str().unwrap_or_default().to_string(),
        });
    }

    let Some(host_str) = url.host_str() else {
        return Err(EgroupError::DisallowedHost {
            host: String::new(),
        });
    };

    match url.scheme() {
        "https" => {
            let host_ok = allowed_hosts
                .iter()
                .any(|allowed| host_str.eq_ignore_ascii_case(allowed));
            if !host_ok {
                return Err(EgroupError::DisallowedHost {
                    host: host_str.to_string(),
                });
            }
            if let Some(port) = url.port()
                && port != 443
            {
                return Err(EgroupError::DisallowedHost {
                    host: format!("{host_str}:{port}"),
                });
            }
            Ok(())
        }
        "http" => {
            if !allow_http_loopback_for_tests {
                return Err(EgroupError::InsecureScheme);
            }
            if is_exact_loopback(url) {
                Ok(())
            } else {
                Err(EgroupError::InsecureScheme)
            }
        }
        _ => Err(EgroupError::InsecureScheme),
    }
}

pub(crate) fn is_exact_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip == Ipv4Addr::LOCALHOST,
        Some(Host::Ipv6(ip)) => ip == Ipv6Addr::LOCALHOST,
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}
