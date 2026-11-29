use crate::client::{ClientConfig, EgroupHttpClient, HttpResponsePayload};
use crate::dart::{
    CorpCodeEntry, DartCompanyRecord, looks_like_html, parse_corp_code_xml_with_limits,
};
use crate::error::{EgroupError, Result};
use crate::security::{
    OPENDART_API_KEY_ENV_VARS, SecretString, load_opendart_api_key, load_opendart_api_key_with,
    redact_secrets,
};
use crate::xml::{XmlParseLimits, decode_xml_bytes_strict, looks_like_xml_bytes};
use quick_xml::Reader;
use quick_xml::events::{BytesRef, Event};
use serde::Deserialize;
use std::io::{Cursor, Read};
use url::Url;
use zip::{ZipArchive, ZipReadOptions};

/// Safety bounds for downloading and extracting OpenDART `corpCode.xml` ZIP archives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipLimits {
    pub max_compressed_bytes: usize,
    pub max_uncompressed_bytes: usize,
    pub max_entries: usize,
    pub max_compression_ratio: usize,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_compressed_bytes: 10 * 1024 * 1024,   // 10 MiB
            max_uncompressed_bytes: 64 * 1024 * 1024, // 64 MiB
            max_entries: 10,
            max_compression_ratio: 100,
        }
    }
}

/// Opt-in OpenDART API client (`https://opendart.fss.or.kr/api/`).
///
/// API credentials are held inside `SecretString` and redacted across all error paths.
#[derive(Debug, Clone)]
pub struct OpenDartClient {
    http: EgroupHttpClient,
    api_key: SecretString,
}

impl OpenDartClient {
    /// Constructs a client from `DART_API_KEY` (or fallback `OPENDART_API_KEY`) using default HTTP config.
    pub fn from_env() -> Result<Self> {
        Self::from_env_with_config(ClientConfig::default())
    }

    /// Constructs a client from `DART_API_KEY` (or fallback `OPENDART_API_KEY`) with custom `ClientConfig`.
    pub fn from_env_with_config(config: ClientConfig) -> Result<Self> {
        let api_key = load_opendart_api_key()?.ok_or(EgroupError::MissingApiKey {
            env_vars: OPENDART_API_KEY_ENV_VARS,
        })?;
        let http = EgroupHttpClient::opendart_from_env_or_default(config)?;
        Ok(Self { http, api_key })
    }

    /// Constructs a client using a custom thread-safe environment lookup closure (useful for tests).
    pub fn from_env_with_key_lookup<F>(config: ClientConfig, lookup: F) -> Result<Self>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let api_key = load_opendart_api_key_with(lookup)?.ok_or(EgroupError::MissingApiKey {
            env_vars: OPENDART_API_KEY_ENV_VARS,
        })?;
        let http = EgroupHttpClient::opendart_from_env_or_default(config)?;
        Ok(Self { http, api_key })
    }

    /// Constructs a client with an explicitly provided `EgroupHttpClient` and `SecretString`.
    pub fn with_client_and_key(http: EgroupHttpClient, api_key: SecretString) -> Self {
        Self { http, api_key }
    }

    /// Returns a reference to the underlying `EgroupHttpClient` without exposing credentials.
    pub fn http_client(&self) -> &EgroupHttpClient {
        &self.http
    }

    /// Queries OpenDART `company.json` for a single 8-digit `corp_code` (preserving leading zeros).
    pub async fn fetch_company(&self, corp_code: &str) -> Result<DartCompanyRecord> {
        let trimmed = corp_code.trim();
        if trimmed.len() != 8 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err(EgroupError::InvalidInput {
                field: "corp_code".to_string(),
                reason: "must be exactly 8 ASCII digits (leading zeros preserved)".to_string(),
            });
        }

        let endpoint = build_opendart_endpoint(self.http.base_url(), "company.json")?;
        let payload = self
            .http
            .get_with_secret(
                &endpoint,
                &[("corp_code", trimmed.to_string())],
                Some(("crtfc_key", &self.api_key)),
            )
            .await?;

        let secrets = [&self.api_key];
        check_http_status(&payload, &secrets)?;

        if payload.body.is_empty() {
            return Err(EgroupError::Network(
                "OpenDART company.json returned empty body".to_string(),
            ));
        }

        let raw: RawOpenDartCompanyResponse = match serde_json::from_slice(&payload.body) {
            Ok(parsed) => parsed,
            Err(err) => {
                if payload_looks_like_xml(&payload.body) {
                    return Err(parse_opendart_xml_error_payload(
                        &payload.body,
                        payload.content_type.as_deref(),
                        &secrets,
                    ));
                }
                return Err(EgroupError::Network(format!(
                    "failed to parse OpenDART company.json response: {}",
                    redact_secrets(&err.to_string(), &secrets)
                )));
            }
        };

        let status = raw.status.trim();
        if status != "000" {
            let msg = raw.message.as_deref().unwrap_or("").trim();
            return Err(EgroupError::ServiceXmlError {
                result_code: redact_secrets(status, &secrets),
                result_msg: redact_secrets(msg, &secrets),
            });
        }

        let corp_name = raw
            .corp_name
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                EgroupError::Network(
                    "OpenDART company.json returned status 000 without corp_name".to_string(),
                )
            })?;

        let corp_code_val = raw
            .corp_code
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| trimmed.to_string());

        Ok(DartCompanyRecord {
            status: Some(raw.status),
            message: raw.message,
            corp_code: corp_code_val,
            corp_name,
            corp_name_eng: raw.corp_name_eng,
            stock_name: raw.stock_name,
            stock_code: raw.stock_code,
            ceo_nm: raw.ceo_nm,
            corp_cls: raw.corp_cls,
            jurir_no: raw.jurir_no,
            bizr_no: raw.bizr_no,
            adres: raw.adres,
            hm_url: raw.hm_url,
            ir_url: raw.ir_url,
            phn_no: raw.phn_no,
            fax_no: raw.fax_no,
            induty_code: raw.induty_code,
            est_dt: raw.est_dt,
            acc_mt: raw.acc_mt,
        })
    }

    /// Downloads and safely extracts OpenDART `corpCode.xml` (`CORPCODE.xml` inside ZIP).
    ///
    /// Note: `CorpCodeEntry` does NOT include `jurir_no` because `corpCode.xml` never provides it.
    pub async fn fetch_corp_code_zip(&self, limits: ZipLimits) -> Result<Vec<CorpCodeEntry>> {
        validate_zip_limits(&limits)?;

        let endpoint = build_opendart_endpoint(self.http.base_url(), "corpCode.xml")?;
        let payload = self
            .http
            .get_with_secret(&endpoint, &[], Some(("crtfc_key", &self.api_key)))
            .await?;

        let secrets = [&self.api_key];
        check_http_status(&payload, &secrets)?;

        parse_corp_code_zip_bytes_with_secrets(
            &payload.body,
            payload.content_type.as_deref(),
            limits,
            &secrets,
        )
    }
}

#[derive(Debug, Deserialize)]
struct RawOpenDartCompanyResponse {
    status: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    corp_code: Option<String>,
    #[serde(default)]
    corp_name: Option<String>,
    #[serde(default)]
    corp_name_eng: Option<String>,
    #[serde(default)]
    stock_name: Option<String>,
    #[serde(default)]
    stock_code: Option<String>,
    #[serde(default)]
    ceo_nm: Option<String>,
    #[serde(default)]
    corp_cls: Option<String>,
    #[serde(default)]
    jurir_no: Option<String>,
    #[serde(default)]
    bizr_no: Option<String>,
    #[serde(default)]
    adres: Option<String>,
    #[serde(default)]
    hm_url: Option<String>,
    #[serde(default)]
    ir_url: Option<String>,
    #[serde(default)]
    phn_no: Option<String>,
    #[serde(default)]
    fax_no: Option<String>,
    #[serde(default)]
    induty_code: Option<String>,
    #[serde(default)]
    est_dt: Option<String>,
    #[serde(default)]
    acc_mt: Option<String>,
}

/// Validates and parses an OpenDART `corpCode.xml` ZIP payload (or HTTP 200 XML error payload).
pub fn parse_corp_code_zip_bytes(bytes: &[u8], limits: ZipLimits) -> Result<Vec<CorpCodeEntry>> {
    parse_corp_code_zip_bytes_with_secrets(bytes, None, limits, &[])
}

pub(crate) fn parse_corp_code_zip_bytes_with_secrets(
    bytes: &[u8],
    content_type: Option<&str>,
    limits: ZipLimits,
    secrets: &[&SecretString],
) -> Result<Vec<CorpCodeEntry>> {
    validate_zip_limits(&limits)?;

    if bytes.len() > limits.max_compressed_bytes {
        return Err(EgroupError::ZipLimitExceeded {
            reason: format!(
                "ZIP payload size {} bytes exceeds max_compressed_bytes ({})",
                bytes.len(),
                limits.max_compressed_bytes
            ),
        });
    }

    if payload_looks_like_xml(bytes) {
        return Err(parse_opendart_xml_error_payload(
            bytes,
            content_type,
            secrets,
        ));
    }

    if !bytes.starts_with(b"PK\x03\x04") {
        return Err(EgroupError::Network(
            "invalid OpenDART corpCode.xml payload: missing ZIP magic bytes (PK\\x03\\x04)"
                .to_string(),
        ));
    }

    validate_raw_zip_structure(bytes, secrets)?;

    let mut archive = ZipArchive::with_config(
        zip::read::Config {
            archive_offset: zip::read::ArchiveOffset::Known(0),
        },
        Cursor::new(bytes),
    )
    .map_err(|err| {
        EgroupError::Network(format!(
            "invalid OpenDART ZIP archive: {}",
            redact_secrets(&err.to_string(), secrets)
        ))
    })?;

    if archive.len() > limits.max_entries {
        return Err(EgroupError::ZipLimitExceeded {
            reason: format!(
                "ZIP entry count {} exceeds max_entries ({})",
                archive.len(),
                limits.max_entries
            ),
        });
    }

    if archive.is_empty() {
        return Err(EgroupError::XmlParse(
            "OpenDART ZIP archive contains no entries".to_string(),
        ));
    }

    if archive.has_duplicate_names() {
        return Err(EgroupError::ZipLimitExceeded {
            reason: "ZIP archive contains duplicate entry names".to_string(),
        });
    }

    let has_overlap =
        archive
            .has_overlapping_entries()
            .map_err(|err| EgroupError::ZipLimitExceeded {
                reason: format!(
                    "failed to inspect ZIP entry offsets: {}",
                    redact_secrets(&err.to_string(), secrets)
                ),
            })?;
    if has_overlap {
        return Err(EgroupError::ZipLimitExceeded {
            reason: "ZIP archive contains overlapping entries".to_string(),
        });
    }

    let mut declared_compressed_total: u64 = 0;
    let mut declared_uncompressed_total: u64 = 0;
    let mut corpcode_index: Option<usize> = None;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|err| EgroupError::ZipLimitExceeded {
                reason: format!(
                    "failed to read ZIP entry #{i}: {}",
                    redact_secrets(&err.to_string(), secrets)
                ),
            })?;

        let raw_name = entry.name().map_err(|err| EgroupError::PathViolation {
            path: redact_secrets(&err.to_string(), secrets),
        })?;
        let is_dir = entry.is_dir();
        let enclosed_ok = entry.enclosed_name().is_some();

        validate_zip_entry_name(raw_name.as_ref(), enclosed_ok, is_dir, secrets)?;

        if entry.is_symlink() {
            return Err(EgroupError::PathViolation {
                path: redact_secrets(raw_name.as_ref(), secrets),
            });
        }
        if entry.encrypted() {
            return Err(EgroupError::ZipLimitExceeded {
                reason: format!(
                    "encrypted ZIP entry '{}' is not supported",
                    redact_secrets(raw_name.as_ref(), secrets)
                ),
            });
        }

        let comp = entry.compressed_size();
        let uncomp = entry.size();
        declared_compressed_total = declared_compressed_total.saturating_add(comp);
        declared_uncompressed_total = declared_uncompressed_total.saturating_add(uncomp);

        if declared_compressed_total > limits.max_compressed_bytes as u64 {
            return Err(EgroupError::ZipLimitExceeded {
                reason: format!(
                    "declared compressed ZIP size {declared_compressed_total} exceeds max_compressed_bytes ({})",
                    limits.max_compressed_bytes
                ),
            });
        }
        if declared_uncompressed_total > limits.max_uncompressed_bytes as u64 {
            return Err(EgroupError::ZipLimitExceeded {
                reason: format!(
                    "declared uncompressed ZIP size {declared_uncompressed_total} exceeds max_uncompressed_bytes ({})",
                    limits.max_uncompressed_bytes
                ),
            });
        }
        if uncomp > 0
            && (comp == 0 || uncomp > comp.saturating_mul(limits.max_compression_ratio as u64))
        {
            return Err(EgroupError::ZipLimitExceeded {
                reason: format!(
                    "ZIP entry '{}' declared compression ratio exceeds max_compression_ratio ({})",
                    redact_secrets(raw_name.as_ref(), secrets),
                    limits.max_compression_ratio
                ),
            });
        }

        if !is_dir && raw_name.eq_ignore_ascii_case("CORPCODE.xml") {
            if corpcode_index.is_some() {
                return Err(EgroupError::ZipLimitExceeded {
                    reason: "ZIP archive contains duplicate CORPCODE.xml entries".to_string(),
                });
            }
            corpcode_index = Some(i);
        }
    }

    archive
        .validate_header_consistency()
        .map_err(|err| EgroupError::ZipLimitExceeded {
            reason: format!(
                "ZIP header consistency check failed: {}",
                redact_secrets(&err.to_string(), secrets)
            ),
        })?;

    let Some(idx) = corpcode_index else {
        return Err(EgroupError::XmlParse(
            "OpenDART ZIP archive does not contain CORPCODE.xml".to_string(),
        ));
    };

    let mut entry = archive
        .by_index_with_options(idx, ZipReadOptions::new().enforce_header_consistency(true))
        .map_err(|err| EgroupError::ZipLimitExceeded {
            reason: format!(
                "failed to open CORPCODE.xml entry: {}",
                redact_secrets(&err.to_string(), secrets)
            ),
        })?;
    let actual_comp = entry.compressed_size();
    let max_ratio_bytes = (bytes.len() as u64).saturating_mul(limits.max_compression_ratio as u64);
    let effective_read_cap = (limits.max_uncompressed_bytes as u64).min(max_ratio_bytes);
    let max_read = effective_read_cap.saturating_add(1);
    let mut xml_bytes = Vec::new();
    (&mut entry)
        .take(max_read)
        .read_to_end(&mut xml_bytes)
        .map_err(|err| EgroupError::ZipLimitExceeded {
            reason: format!(
                "failed to decompress CORPCODE.xml: {}",
                redact_secrets(&err.to_string(), secrets)
            ),
        })?;

    if xml_bytes.len() > limits.max_uncompressed_bytes {
        return Err(EgroupError::ZipLimitExceeded {
            reason: format!(
                "decompressed CORPCODE.xml exceeds max_uncompressed_bytes ({})",
                limits.max_uncompressed_bytes
            ),
        });
    }

    let actual_uncomp = xml_bytes.len() as u64;
    if actual_uncomp > effective_read_cap {
        return Err(EgroupError::ZipLimitExceeded {
            reason: format!(
                "decompressed CORPCODE.xml exceeds max_compression_ratio ({}) relative to archive size ({} bytes)",
                limits.max_compression_ratio,
                bytes.len()
            ),
        });
    }

    let effective_comp = actual_comp.min(bytes.len() as u64);
    if actual_uncomp > 0
        && (effective_comp == 0
            || actual_uncomp > effective_comp.saturating_mul(limits.max_compression_ratio as u64)
            || actual_uncomp > max_ratio_bytes)
    {
        return Err(EgroupError::ZipLimitExceeded {
            reason: format!(
                "actual CORPCODE.xml compression ratio exceeds max_compression_ratio ({})",
                limits.max_compression_ratio
            ),
        });
    }

    let xml_limits = XmlParseLimits {
        max_bytes: limits.max_uncompressed_bytes,
        max_depth: 64,
    };
    parse_corp_code_xml_with_limits(&xml_bytes, &xml_limits, secrets)
}

fn validate_zip_limits(limits: &ZipLimits) -> Result<()> {
    if limits.max_compressed_bytes == 0
        || limits.max_uncompressed_bytes == 0
        || limits.max_entries == 0
        || limits.max_compression_ratio == 0
    {
        return Err(EgroupError::ZipLimitExceeded {
            reason: "ZIP limits must all be >= 1".to_string(),
        });
    }
    Ok(())
}

fn validate_zip_entry_name(
    name: &str,
    enclosed_ok: bool,
    is_dir: bool,
    secrets: &[&SecretString],
) -> Result<()> {
    if name.is_empty()
        || name.contains('\0')
        || name.contains('\\')
        || name.contains(':')
        || name.starts_with('/')
        || !enclosed_ok
    {
        return Err(EgroupError::PathViolation {
            path: redact_secrets(name, secrets),
        });
    }

    let check_path = if is_dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };

    if check_path.is_empty()
        || check_path
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err(EgroupError::PathViolation {
            path: redact_secrets(name, secrets),
        });
    }

    Ok(())
}

fn build_opendart_endpoint(base_url: &Url, endpoint_name: &str) -> Result<Url> {
    let mut url = base_url.clone();
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| EgroupError::InvalidInput {
                field: "base_url".to_string(),
                reason: "base URL cannot have path segments".to_string(),
            })?;
        segments.pop_if_empty();
        segments.push(endpoint_name);
    }
    Ok(url)
}

fn check_http_status(payload: &HttpResponsePayload, secrets: &[&SecretString]) -> Result<()> {
    if payload.status == 401 || payload.status == 403 {
        let redacted = redact_secrets(&String::from_utf8_lossy(&payload.body), secrets);
        let trimmed = redacted.trim();
        let detail = if trimmed.is_empty() {
            "empty authentication error response".to_string()
        } else {
            truncate_str(trimmed, 512)
        };
        return Err(EgroupError::HttpAuthDenied {
            status: payload.status,
            detail,
        });
    }

    if !(200..300).contains(&payload.status) {
        let redacted = redact_secrets(&String::from_utf8_lossy(&payload.body), secrets);
        return Err(EgroupError::Network(format!(
            "OpenDART HTTP {} error: {}",
            payload.status,
            truncate_str(redacted.trim(), 512)
        )));
    }

    Ok(())
}

fn payload_looks_like_xml(bytes: &[u8]) -> bool {
    looks_like_xml_bytes(bytes)
}

fn parse_opendart_xml_error_payload(
    bytes: &[u8],
    content_type: Option<&str>,
    secrets: &[&SecretString],
) -> EgroupError {
    let decoded = match decode_xml_bytes_strict(bytes, content_type) {
        Ok(text) => text,
        Err(EgroupError::XmlParse(msg)) => {
            return EgroupError::XmlParse(redact_secrets(&msg, secrets));
        }
        Err(err) => return err,
    };

    if looks_like_html(&decoded) {
        return EgroupError::XmlParse(
            "received HTML instead of OpenDART corpCode.xml ZIP".to_string(),
        );
    }

    let mut reader = Reader::from_str(&decoded);
    reader.config_mut().check_end_names = true;

    let mut stack: Vec<String> = Vec::new();
    let mut root_closed = false;
    let mut is_result_root = false;
    let mut status: Option<String> = None;
    let mut message: Option<String> = None;
    let mut leaf_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if root_closed {
                    return EgroupError::XmlParse(
                        "unexpected trailing XML content in OpenDART error response".to_string(),
                    );
                }
                let tag = e.local_name().as_ref().to_string();
                stack.push(tag.clone());
                if stack.len() > 32 {
                    return EgroupError::XmlParse(
                        "XML nesting depth exceeds limit in OpenDART error response".to_string(),
                    );
                }
                if stack.len() == 1 && tag == "result" {
                    is_result_root = true;
                }
                leaf_text.clear();
            }
            Ok(Event::Empty(e)) => {
                if root_closed {
                    return EgroupError::XmlParse(
                        "unexpected trailing XML content in OpenDART error response".to_string(),
                    );
                }
                let tag = e.local_name().into_inner();
                if stack.is_empty() {
                    if tag == "result" {
                        is_result_root = true;
                    }
                    root_closed = true;
                } else if is_result_root && stack.len() == 1 {
                    if tag == "status" {
                        status = Some(String::new());
                    } else if tag == "message" {
                        message = Some(String::new());
                    }
                }
                leaf_text.clear();
            }
            Ok(Event::End(e)) => {
                let end_tag = e.local_name().into_inner();
                let Some(open_tag) = stack.pop() else {
                    return EgroupError::XmlParse(format!("unexpected closing tag </{end_tag}>"));
                };
                if open_tag != end_tag {
                    return EgroupError::XmlParse(format!(
                        "mismatched closing tag </{end_tag}> for <{open_tag}>"
                    ));
                }
                if is_result_root && stack.len() == 1 {
                    if open_tag == "status" {
                        status = Some(leaf_text.trim().to_string());
                    } else if open_tag == "message" {
                        message = Some(leaf_text.trim().to_string());
                    }
                }
                leaf_text.clear();
                if stack.is_empty() {
                    root_closed = true;
                }
            }
            Ok(Event::Text(e)) => leaf_text.push_str(&e.xml10_content()),
            Ok(Event::CData(e)) => leaf_text.push_str(&e.xml10_content()),
            Ok(Event::GeneralRef(e)) => {
                if let Err(err) = append_general_ref(&e, &mut leaf_text, secrets) {
                    return err;
                }
            }
            Ok(Event::DocType(e)) => {
                let dt = e.xml10_content();
                if dt.trim_start().to_ascii_lowercase().starts_with("html") {
                    return EgroupError::XmlParse(
                        "received HTML DOCTYPE instead of OpenDART corpCode.xml ZIP".to_string(),
                    );
                }
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_)) => {}
            Ok(Event::Eof) => {
                if !root_closed || !stack.is_empty() {
                    return EgroupError::XmlParse(
                        "unexpected EOF in OpenDART XML error response".to_string(),
                    );
                }
                break;
            }
            Err(err) => {
                return EgroupError::XmlParse(format!(
                    "malformed OpenDART XML error response: {}",
                    redact_secrets(&err.to_string(), secrets)
                ));
            }
        }
    }

    if is_result_root
        && let Some(code) = status
        && code != "000"
    {
        return EgroupError::ServiceXmlError {
            result_code: redact_secrets(&code, secrets),
            result_msg: redact_secrets(message.as_deref().unwrap_or(""), secrets),
        };
    }

    EgroupError::XmlParse(format!(
        "unexpected XML payload instead of OpenDART ZIP: {}",
        redact_secrets(decoded.trim(), secrets)
    ))
}

fn append_general_ref(
    eref: &BytesRef<'_>,
    out: &mut String,
    secrets: &[&SecretString],
) -> Result<()> {
    if let Some(ch) = eref.resolve_char_ref().map_err(|err| {
        EgroupError::XmlParse(redact_secrets(
            &format!("invalid XML character reference: {err}"),
            secrets,
        ))
    })? {
        out.push(ch);
        return Ok(());
    }

    let entity_name = eref.xml10_content();
    match entity_name.as_ref() {
        "amp" => out.push('&'),
        "lt" => out.push('<'),
        "gt" => out.push('>'),
        "quot" => out.push('"'),
        "apos" => out.push('\''),
        other => {
            return Err(EgroupError::XmlParse(redact_secrets(
                &format!("unsupported XML entity '&{other};'"),
                secrets,
            )));
        }
    }
    Ok(())
}

fn validate_raw_zip_structure(bytes: &[u8], secrets: &[&SecretString]) -> Result<()> {
    if bytes.len() < 22 {
        return Err(EgroupError::Network(
            "invalid OpenDART ZIP archive: truncated EOCD record".to_string(),
        ));
    }

    let min_eocd = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let mut trailing_eocd_pos: Option<usize> = None;
    for pos in (min_eocd..=bytes.len() - 22).rev() {
        if &bytes[pos..pos + 4] == b"PK\x05\x06" {
            let comment_len = usize::from(u16::from_le_bytes([bytes[pos + 20], bytes[pos + 21]]));
            if pos + 22 + comment_len == bytes.len() {
                trailing_eocd_pos = Some(pos);
                break;
            }
        }
    }

    let Some(eocd_pos) = trailing_eocd_pos else {
        return Err(EgroupError::Network(
            "invalid OpenDART ZIP archive: missing or non-trailing End of Central Directory record"
                .to_string(),
        ));
    };

    let comment = &bytes[eocd_pos + 22..];
    if comment.windows(4).any(|w| w == b"PK\x05\x06") {
        return Err(EgroupError::ZipLimitExceeded {
            reason: "ZIP comment contains nested EOCD signature".to_string(),
        });
    }

    let disk_num = u16::from_le_bytes([bytes[eocd_pos + 4], bytes[eocd_pos + 5]]);
    let disk_cd = u16::from_le_bytes([bytes[eocd_pos + 6], bytes[eocd_pos + 7]]);
    let disk_entries = u16::from_le_bytes([bytes[eocd_pos + 8], bytes[eocd_pos + 9]]);
    let total_entries = u16::from_le_bytes([bytes[eocd_pos + 10], bytes[eocd_pos + 11]]);
    let cd_size_32 = u32::from_le_bytes([
        bytes[eocd_pos + 12],
        bytes[eocd_pos + 13],
        bytes[eocd_pos + 14],
        bytes[eocd_pos + 15],
    ]);
    let cd_offset_32 = u32::from_le_bytes([
        bytes[eocd_pos + 16],
        bytes[eocd_pos + 17],
        bytes[eocd_pos + 18],
        bytes[eocd_pos + 19],
    ]);

    let has_z64_locator = eocd_pos >= 20 && &bytes[eocd_pos - 20..eocd_pos - 16] == b"PK\x06\x07";
    let is_z64_sentinel = disk_num == u16::MAX
        || disk_cd == u16::MAX
        || disk_entries == u16::MAX
        || total_entries == u16::MAX
        || cd_size_32 == u32::MAX
        || cd_offset_32 == u32::MAX;

    let (cd_offset, cd_size, entry_count, expected_cd_end) = if has_z64_locator && is_z64_sentinel {
        let loc_pos = eocd_pos - 20;
        let loc_disk_with_z64 = u32::from_le_bytes([
            bytes[loc_pos + 4],
            bytes[loc_pos + 5],
            bytes[loc_pos + 6],
            bytes[loc_pos + 7],
        ]);
        let z64_offset_u64 = u64::from_le_bytes(
            bytes[loc_pos + 8..loc_pos + 16]
                .try_into()
                .unwrap_or([0; 8]),
        );
        let total_disks = u32::from_le_bytes([
            bytes[loc_pos + 16],
            bytes[loc_pos + 17],
            bytes[loc_pos + 18],
            bytes[loc_pos + 19],
        ]);
        if loc_disk_with_z64 != 0 || total_disks > 1 {
            return Err(EgroupError::ZipLimitExceeded {
                reason:
                    "multi-disk ZIP64 archives are not supported (rejected trailing multi-disk EOCD)"
                        .to_string(),
            });
        }
        let z64_pos =
            usize::try_from(z64_offset_u64).map_err(|_| EgroupError::ZipLimitExceeded {
                reason: "ZIP64 EOCD offset overflows address space".to_string(),
            })?;
        if z64_pos + 56 > loc_pos || &bytes[z64_pos..z64_pos + 4] != b"PK\x06\x06" {
            return Err(EgroupError::Network(
                "invalid OpenDART ZIP64 EOCD record".to_string(),
            ));
        }
        let z64_disk_num = u32::from_le_bytes(
            bytes[z64_pos + 16..z64_pos + 20]
                .try_into()
                .unwrap_or([0; 4]),
        );
        let z64_disk_cd = u32::from_le_bytes(
            bytes[z64_pos + 20..z64_pos + 24]
                .try_into()
                .unwrap_or([0; 4]),
        );
        let z64_disk_entries = u64::from_le_bytes(
            bytes[z64_pos + 24..z64_pos + 32]
                .try_into()
                .unwrap_or([0; 8]),
        );
        let z64_total_entries = u64::from_le_bytes(
            bytes[z64_pos + 32..z64_pos + 40]
                .try_into()
                .unwrap_or([0; 8]),
        );
        let z64_cd_size = u64::from_le_bytes(
            bytes[z64_pos + 40..z64_pos + 48]
                .try_into()
                .unwrap_or([0; 8]),
        );
        let z64_cd_offset = u64::from_le_bytes(
            bytes[z64_pos + 48..z64_pos + 56]
                .try_into()
                .unwrap_or([0; 8]),
        );
        if z64_disk_num != 0 || z64_disk_cd != 0 || z64_disk_entries != z64_total_entries {
            return Err(EgroupError::ZipLimitExceeded {
                reason:
                    "multi-disk ZIP64 archives are not supported (rejected trailing multi-disk EOCD)"
                        .to_string(),
            });
        }
        let off = usize::try_from(z64_cd_offset).map_err(|_| EgroupError::ZipLimitExceeded {
            reason: "ZIP64 central directory offset overflows address space".to_string(),
        })?;
        let sz = usize::try_from(z64_cd_size).map_err(|_| EgroupError::ZipLimitExceeded {
            reason: "ZIP64 central directory size overflows address space".to_string(),
        })?;
        let cnt =
            usize::try_from(z64_total_entries).map_err(|_| EgroupError::ZipLimitExceeded {
                reason: "ZIP64 central directory entry count overflows address space".to_string(),
            })?;
        (off, sz, cnt, z64_pos)
    } else {
        if disk_num != 0 || disk_cd != 0 || disk_entries != total_entries {
            return Err(EgroupError::ZipLimitExceeded {
                reason:
                    "multi-disk or split ZIP archives are not supported (rejected trailing multi-disk EOCD)"
                        .to_string(),
            });
        }
        (
            cd_offset_32 as usize,
            cd_size_32 as usize,
            usize::from(total_entries),
            eocd_pos,
        )
    };

    let Some(cd_end) = cd_offset.checked_add(cd_size) else {
        return Err(EgroupError::Network(
            "invalid OpenDART ZIP archive: central directory range overflow".to_string(),
        ));
    };
    if cd_end > expected_cd_end {
        return Err(EgroupError::Network(
            "invalid OpenDART ZIP archive: central directory extends past EOCD".to_string(),
        ));
    }
    if cd_end < expected_cd_end
        && bytes[cd_end..expected_cd_end]
            .windows(4)
            .any(|w| w == b"PK\x05\x06" || w == b"PK\x01\x02" || w == b"PK\x03\x04")
    {
        return Err(EgroupError::ZipLimitExceeded {
            reason: "ZIP archive contains unexpected trailing headers or multiple EOCD records"
                .to_string(),
        });
    }

    let cd_slice = &bytes[cd_offset..cd_end];
    let mut cursor = 0usize;
    for _ in 0..entry_count {
        if cursor + 46 > cd_slice.len() || &cd_slice[cursor..cursor + 4] != b"PK\x01\x02" {
            return Err(EgroupError::Network(
                "invalid OpenDART ZIP archive: malformed central directory file header".to_string(),
            ));
        }
        let name_len = usize::from(u16::from_le_bytes([
            cd_slice[cursor + 28],
            cd_slice[cursor + 29],
        ]));
        let extra_len = usize::from(u16::from_le_bytes([
            cd_slice[cursor + 30],
            cd_slice[cursor + 31],
        ]));
        let comment_len = usize::from(u16::from_le_bytes([
            cd_slice[cursor + 32],
            cd_slice[cursor + 33],
        ]));
        let disk_start = u16::from_le_bytes([cd_slice[cursor + 34], cd_slice[cursor + 35]]);
        if disk_start != 0 && disk_start != u16::MAX {
            return Err(EgroupError::ZipLimitExceeded {
                reason: "multi-disk central directory entry is not supported".to_string(),
            });
        }
        let lfh_offset_32 = u32::from_le_bytes([
            cd_slice[cursor + 42],
            cd_slice[cursor + 43],
            cd_slice[cursor + 44],
            cd_slice[cursor + 45],
        ]);
        let Some(entry_end) = cursor
            .checked_add(46)
            .and_then(|n| n.checked_add(name_len))
            .and_then(|n| n.checked_add(extra_len))
            .and_then(|n| n.checked_add(comment_len))
        else {
            return Err(EgroupError::Network(
                "invalid OpenDART ZIP archive: central directory header length overflow"
                    .to_string(),
            ));
        };
        if entry_end > cd_slice.len() {
            return Err(EgroupError::Network(
                "invalid OpenDART ZIP archive: truncated central directory entry".to_string(),
            ));
        }
        let extra_start = cursor + 46 + name_len;
        let cd_extra = &cd_slice[extra_start..extra_start + extra_len];
        validate_extra_fields(cd_extra, "central directory", secrets)?;

        if lfh_offset_32 != u32::MAX {
            let lfh_pos = lfh_offset_32 as usize;
            if lfh_pos + 30 > bytes.len() || &bytes[lfh_pos..lfh_pos + 4] != b"PK\x03\x04" {
                return Err(EgroupError::ZipLimitExceeded {
                    reason: "ZIP central directory points to invalid local file header".to_string(),
                });
            }
            let lfh_name_len = usize::from(u16::from_le_bytes([
                bytes[lfh_pos + 26],
                bytes[lfh_pos + 27],
            ]));
            let lfh_extra_len = usize::from(u16::from_le_bytes([
                bytes[lfh_pos + 28],
                bytes[lfh_pos + 29],
            ]));
            let Some(lfh_end) = lfh_pos
                .checked_add(30)
                .and_then(|n| n.checked_add(lfh_name_len))
                .and_then(|n| n.checked_add(lfh_extra_len))
            else {
                return Err(EgroupError::ZipLimitExceeded {
                    reason: "ZIP local file header length overflow".to_string(),
                });
            };
            if lfh_end > bytes.len() {
                return Err(EgroupError::ZipLimitExceeded {
                    reason: "truncated ZIP local file header".to_string(),
                });
            }
            let lfh_extra = &bytes[lfh_pos + 30 + lfh_name_len..lfh_end];
            validate_extra_fields(lfh_extra, "local file header", secrets)?;
        }

        cursor = entry_end;
    }

    Ok(())
}

fn validate_extra_fields(extra: &[u8], header_kind: &str, secrets: &[&SecretString]) -> Result<()> {
    let mut pos = 0usize;
    let mut saw_zip64 = false;
    let mut saw_upath = false;
    let mut saw_aes = false;

    while pos < extra.len() {
        if pos + 4 > extra.len() {
            return Err(EgroupError::ZipLimitExceeded {
                reason: format!(
                    "malformed truncated extra field in ZIP {}",
                    redact_secrets(header_kind, secrets)
                ),
            });
        }
        let tag = u16::from_le_bytes([extra[pos], extra[pos + 1]]);
        let len = usize::from(u16::from_le_bytes([extra[pos + 2], extra[pos + 3]]));
        if pos + 4 + len > extra.len() {
            return Err(EgroupError::ZipLimitExceeded {
                reason: format!(
                    "extra field 0x{tag:04X} length overflows ZIP {}",
                    redact_secrets(header_kind, secrets)
                ),
            });
        }
        match tag {
            0x0001 => {
                if saw_zip64 {
                    return Err(EgroupError::ZipLimitExceeded {
                        reason: format!(
                            "duplicate ZIP64 (0x0001) extra field in ZIP {}",
                            redact_secrets(header_kind, secrets)
                        ),
                    });
                }
                saw_zip64 = true;
            }
            0x7075 => {
                if saw_upath {
                    return Err(EgroupError::ZipLimitExceeded {
                        reason: format!(
                            "duplicate Info-ZIP Unicode Path (0x7075) extra field in ZIP {}",
                            redact_secrets(header_kind, secrets)
                        ),
                    });
                }
                saw_upath = true;
            }
            0x9901 => {
                if saw_aes {
                    return Err(EgroupError::ZipLimitExceeded {
                        reason: format!(
                            "duplicate WinZip AES (0x9901) extra field in ZIP {}",
                            redact_secrets(header_kind, secrets)
                        ),
                    });
                }
                saw_aes = true;
            }
            _ => {}
        }
        pos += 4 + len;
    }
    Ok(())
}

fn truncate_str(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", &text[..idx]),
        None => text.to_string(),
    }
}
