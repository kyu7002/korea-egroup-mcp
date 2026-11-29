use crate::client::HttpResponsePayload;
use crate::error::{EgroupError, Result};
use crate::registry::{OperationId, OperationSpec};
use crate::security::{SecretString, redact_secrets};
use encoding_rs::Encoding;
use quick_xml::Reader;
use quick_xml::events::{BytesRef, Event};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum XmlEnvelopeKind {
    FlatOperationRoot,
    ResponseFlat,
    ResponseHeaderBodyItems,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageHeader {
    pub result_code: String,
    pub result_msg: String,
    pub num_of_rows: Option<u32>,
    pub page_no: Option<u32>,
    pub total_count: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiPage {
    pub header: PageHeader,
    pub items: Vec<BTreeMap<String, String>>,
    pub raw_format: XmlEnvelopeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlParseLimits {
    pub max_bytes: usize,
    pub max_depth: usize,
}

impl Default for XmlParseLimits {
    fn default() -> Self {
        Self {
            max_bytes: 10 * 1024 * 1024, // 10 MiB
            max_depth: 64,
        }
    }
}

/// Parses a Korean numeric/monetary string after stripping thousand-separator commas.
///
/// - Empty or whitespace-only input returns `Ok(None)`.
/// - Commas are stripped before parsing with `rust_decimal::Decimal`.
/// - Non-numeric placeholders such as `"N/A"` or `"-"` return `Err(EgroupError::InvalidInput)`.
pub fn parse_korean_decimal(raw: &str) -> Result<Option<Decimal>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let normalized: String = trimmed.chars().filter(|&ch| ch != ',').collect();
    if normalized.is_empty() {
        return Err(EgroupError::InvalidInput {
            field: "decimal".to_string(),
            reason: format!("invalid numeric value '{raw}'"),
        });
    }

    let parsed = normalized
        .parse::<Decimal>()
        .map_err(|err| EgroupError::InvalidInput {
            field: "decimal".to_string(),
            reason: format!("invalid numeric value '{raw}': {err}"),
        })?;
    Ok(Some(parsed))
}

pub fn parse_ftc_response(
    payload: &HttpResponsePayload,
    spec: &OperationSpec,
    limits: &XmlParseLimits,
) -> Result<ApiPage> {
    parse_ftc_response_with_secrets(payload, spec, limits, &[])
}

pub fn parse_ftc_response_with_secrets(
    payload: &HttpResponsePayload,
    spec: &OperationSpec,
    limits: &XmlParseLimits,
    secrets: &[&SecretString],
) -> Result<ApiPage> {
    if payload.body.len() > limits.max_bytes {
        return Err(EgroupError::ResponseTooLarge {
            limit: limits.max_bytes,
            actual: payload.body.len(),
        });
    }

    if payload.status == 401 || payload.status == 403 {
        let decoded = decode_lossy_for_error(&payload.body, payload.content_type.as_deref());
        let detail = if let Some((err_msg, return_auth_msg, reason_code)) =
            try_extract_gateway_error(&decoded, limits.max_depth)
        {
            let mut msg = err_msg;
            if let Some(code) = reason_code {
                msg.push_str(&format!(" (reasonCode={code})"));
            }
            if let Some(auth_msg) = return_auth_msg {
                msg.push_str(&format!(": {auth_msg}"));
            }
            redact_secrets(&msg, secrets)
        } else {
            let trimmed = decoded.trim();
            if trimmed.is_empty() {
                "empty authentication error response".to_string()
            } else {
                redact_secrets(&truncate_for_error(trimmed, 512), secrets)
            }
        };
        return Err(EgroupError::HttpAuthDenied {
            status: payload.status,
            detail,
        });
    }

    if payload.body.is_empty() {
        if !(200..300).contains(&payload.status) {
            return Err(EgroupError::Network(format!(
                "HTTP {} error with empty response body",
                payload.status
            )));
        }
        return Err(EgroupError::XmlParse(
            "empty response body where XML was expected".to_string(),
        ));
    }

    if is_html_content_type(payload.content_type.as_deref()) {
        if !(200..300).contains(&payload.status) {
            let decoded = decode_lossy_for_error(&payload.body, payload.content_type.as_deref());
            return Err(EgroupError::XmlParse(format!(
                "HTTP {} returned HTML error page instead of XML: {}",
                payload.status,
                redact_secrets(&truncate_for_error(decoded.trim(), 256), secrets)
            )));
        }
        return Err(EgroupError::XmlParse(
            "received HTML content-type instead of XML".to_string(),
        ));
    }

    let decoded = match decode_xml_bytes_strict(&payload.body, payload.content_type.as_deref()) {
        Ok(text) => text,
        Err(err) => {
            if !(200..300).contains(&payload.status) {
                let lossy = decode_lossy_for_error(&payload.body, payload.content_type.as_deref());
                return Err(EgroupError::Network(format!(
                    "HTTP {} error: {}",
                    payload.status,
                    redact_secrets(&truncate_for_error(lossy.trim(), 256), secrets)
                )));
            }
            return Err(err);
        }
    };

    if looks_like_html(&decoded) {
        return Err(EgroupError::XmlParse(
            "received HTML document instead of XML".to_string(),
        ));
    }

    if let Some((err_msg, return_auth_msg, reason_code)) =
        try_extract_gateway_error(&decoded, limits.max_depth)
    {
        return Err(EgroupError::GatewayXmlError {
            err_msg: redact_secrets(&err_msg, secrets),
            return_auth_msg: return_auth_msg.map(|s| redact_secrets(&s, secrets)),
            reason_code: reason_code.map(|s| redact_secrets(&s, secrets)),
        });
    }

    if !(200..300).contains(&payload.status) {
        return Err(EgroupError::Network(format!(
            "HTTP {} error: {}",
            payload.status,
            redact_secrets(&truncate_for_error(decoded.trim(), 512), secrets)
        )));
    }

    parse_ftc_xml_str(&decoded, spec, limits, secrets)
}

#[derive(Debug, Clone)]
struct StackFrame {
    tag: String,
    has_child: bool,
}

fn parse_ftc_xml_str(
    xml: &str,
    spec: &OperationSpec,
    limits: &XmlParseLimits,
    secrets: &[&SecretString],
) -> Result<ApiPage> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;

    let mut stack: Vec<StackFrame> = Vec::new();
    let mut root_tag: Option<String> = None;
    let mut root_closed = false;
    let mut saw_header_body = false;

    let mut result_code: Option<String> = None;
    let mut result_msg: Option<String> = None;
    let mut num_of_rows_raw: Option<String> = None;
    let mut page_no_raw: Option<String> = None;
    let mut total_count_raw: Option<String> = None;

    let mut items: Vec<BTreeMap<String, String>> = Vec::new();
    let mut item_depth: Option<usize> = None;
    let mut current_item: Option<BTreeMap<String, String>> = None;
    let mut leaf_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if root_closed {
                    return Err(EgroupError::XmlParse(
                        "unexpected trailing XML content after root element".to_string(),
                    ));
                }

                let tag = e.local_name().as_ref().to_string();
                if let Some(parent) = stack.last_mut() {
                    parent.has_child = true;
                }
                stack.push(StackFrame {
                    tag: tag.clone(),
                    has_child: false,
                });

                if stack.len() > limits.max_depth {
                    return Err(EgroupError::XmlParse(format!(
                        "XML nesting depth exceeds limit of {}",
                        limits.max_depth
                    )));
                }

                leaf_text.clear();

                if stack.len() == 1 {
                    validate_ftc_root_tag(&tag, spec)?;
                    root_tag = Some(tag);
                } else if root_tag.as_deref() == Some("response") {
                    if stack.len() == 2 && (tag == "header" || tag == "body") {
                        saw_header_body = true;
                    } else if stack.len() == 2 && is_matching_item_tag(&tag, spec) {
                        item_depth = Some(2);
                        current_item = Some(BTreeMap::new());
                    } else if stack.len() == 3
                        && stack[1].tag == "body"
                        && (tag == "items" || is_matching_item_tag(&tag, spec))
                    {
                        saw_header_body = true;
                        if tag != "items" {
                            item_depth = Some(3);
                            current_item = Some(BTreeMap::new());
                        }
                    } else if stack.len() == 4
                        && stack[1].tag == "body"
                        && stack[2].tag == "items"
                        && is_matching_item_tag(&tag, spec)
                    {
                        saw_header_body = true;
                        item_depth = Some(4);
                        current_item = Some(BTreeMap::new());
                    }
                } else if stack.len() == 2 && is_matching_item_tag(&tag, spec) {
                    item_depth = Some(2);
                    current_item = Some(BTreeMap::new());
                }
            }
            Ok(Event::Empty(e)) => {
                if root_closed {
                    return Err(EgroupError::XmlParse(
                        "unexpected trailing XML content after root element".to_string(),
                    ));
                }
                let depth = stack.len() + 1;
                if depth > limits.max_depth {
                    return Err(EgroupError::XmlParse(format!(
                        "XML nesting depth exceeds limit of {}",
                        limits.max_depth
                    )));
                }
                let tag = e.local_name().into_inner();
                if let Some(parent) = stack.last_mut() {
                    parent.has_child = true;
                }

                if stack.is_empty() {
                    validate_ftc_root_tag(tag, spec)?;
                    root_tag = Some(tag.to_string());
                    root_closed = true;
                } else if let Some(i_depth) = item_depth
                    && stack.len() >= i_depth
                    && let Some(item_map) = current_item.as_mut()
                {
                    let mut parts: Vec<&str> =
                        stack[i_depth..].iter().map(|f| f.tag.as_str()).collect();
                    parts.push(tag);
                    item_map.insert(parts.join("."), String::new());
                } else if is_matching_item_tag(tag, spec)
                    && (stack.len() == 1
                        || (root_tag.as_deref() == Some("response")
                            && stack.len() == 3
                            && stack[1].tag == "body"
                            && stack[2].tag == "items"))
                {
                    if stack.len() == 3 {
                        saw_header_body = true;
                    }
                    items.push(BTreeMap::new());
                } else {
                    if root_tag.as_deref() == Some("response")
                        && stack.len() == 2
                        && stack[1].tag == "body"
                        && tag == "items"
                    {
                        saw_header_body = true;
                    }
                    record_header_field(
                        &stack,
                        tag,
                        "",
                        root_tag.as_deref(),
                        &mut result_code,
                        &mut result_msg,
                        &mut num_of_rows_raw,
                        &mut page_no_raw,
                        &mut total_count_raw,
                    );
                }
                leaf_text.clear();
            }
            Ok(Event::End(e)) => {
                let end_tag = e.local_name().into_inner();
                let current_depth = stack.len();
                let Some(frame) = stack.pop() else {
                    return Err(EgroupError::XmlParse(format!(
                        "unexpected closing tag </{end_tag}>"
                    )));
                };
                if frame.tag != end_tag {
                    return Err(EgroupError::XmlParse(format!(
                        "mismatched closing tag </{end_tag}> for <{}>",
                        frame.tag
                    )));
                }

                if let Some(i_depth) = item_depth {
                    if current_depth == i_depth {
                        if let Some(item_map) = current_item.take() {
                            items.push(item_map);
                        }
                        item_depth = None;
                    } else if current_depth > i_depth
                        && !frame.has_child
                        && let Some(item_map) = current_item.as_mut()
                    {
                        let mut parts: Vec<&str> =
                            stack[i_depth..].iter().map(|f| f.tag.as_str()).collect();
                        parts.push(frame.tag.as_str());
                        item_map.insert(parts.join("."), leaf_text.clone());
                    }
                } else if !frame.has_child {
                    record_header_field(
                        &stack,
                        frame.tag.as_str(),
                        &leaf_text,
                        root_tag.as_deref(),
                        &mut result_code,
                        &mut result_msg,
                        &mut num_of_rows_raw,
                        &mut page_no_raw,
                        &mut total_count_raw,
                    );
                }

                leaf_text.clear();
                if stack.is_empty() {
                    root_closed = true;
                }
            }
            Ok(Event::Text(e)) => {
                leaf_text.push_str(&e.xml10_content());
            }
            Ok(Event::CData(e)) => {
                leaf_text.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) => {
                append_general_ref(&e, &mut leaf_text)?;
            }
            Ok(Event::DocType(e)) => {
                let dt = e.xml10_content();
                if dt.trim_start().to_ascii_lowercase().starts_with("html") {
                    return Err(EgroupError::XmlParse(
                        "received HTML DOCTYPE instead of XML".to_string(),
                    ));
                }
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_)) => {}
            Ok(Event::Eof) => {
                if root_tag.is_none() || !root_closed || !stack.is_empty() {
                    return Err(EgroupError::XmlParse(
                        "unexpected EOF or unclosed XML element".to_string(),
                    ));
                }
                break;
            }
            Err(err) => {
                return Err(EgroupError::XmlParse(format!("malformed XML: {err}")));
            }
        }
    }

    let Some(code_raw) = result_code else {
        return Err(EgroupError::XmlParse(
            "missing <resultCode> in FTC XML response".to_string(),
        ));
    };
    let code = code_raw.trim().to_string();
    if code.is_empty() {
        return Err(EgroupError::XmlParse(
            "empty <resultCode> in FTC XML response".to_string(),
        ));
    }

    let msg = result_msg.unwrap_or_default().trim().to_string();
    if code != "00" {
        return Err(EgroupError::ServiceXmlError {
            result_code: redact_secrets(&code, secrets),
            result_msg: redact_secrets(&msg, secrets),
        });
    }

    let num_of_rows = parse_optional_int::<u32>(num_of_rows_raw.as_deref(), "numOfRows")?;
    let page_no = parse_optional_int::<u32>(page_no_raw.as_deref(), "pageNo")?;
    let total_count = parse_optional_int::<u64>(total_count_raw.as_deref(), "totalCount")?;

    let raw_format = match root_tag.as_deref() {
        Some("response") if saw_header_body => XmlEnvelopeKind::ResponseHeaderBodyItems,
        Some("response") => XmlEnvelopeKind::ResponseFlat,
        _ => XmlEnvelopeKind::FlatOperationRoot,
    };

    Ok(ApiPage {
        header: PageHeader {
            result_code: code,
            result_msg: msg,
            num_of_rows,
            page_no,
            total_count,
        },
        items,
        raw_format,
    })
}

fn validate_ftc_root_tag(tag: &str, spec: &OperationSpec) -> Result<()> {
    let op_root_without_api = spec.operation_path.strip_suffix("Api");
    if tag == "response" || tag == spec.root_tag || Some(tag) == op_root_without_api {
        Ok(())
    } else {
        Err(EgroupError::XmlParse(format!(
            "unexpected XML root <{tag}> for operation '{}'",
            spec.operation_path
        )))
    }
}

fn is_matching_item_tag(tag: &str, spec: &OperationSpec) -> bool {
    if tag == spec.item_tag || tag == "item" {
        return true;
    }
    if spec.id == OperationId::HoldingProgCompStusList && tag == "holdingProgCompStus" {
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn record_header_field(
    parent_stack: &[StackFrame],
    tag: &str,
    value: &str,
    root_tag: Option<&str>,
    result_code: &mut Option<String>,
    result_msg: &mut Option<String>,
    num_of_rows: &mut Option<String>,
    page_no: &mut Option<String>,
    total_count: &mut Option<String>,
) {
    let is_flat_header = parent_stack.len() == 1;
    let is_nested_header = root_tag == Some("response")
        && parent_stack.len() == 2
        && (parent_stack[1].tag == "header" || parent_stack[1].tag == "body");

    if !is_flat_header && !is_nested_header {
        return;
    }

    match tag {
        "resultCode" => *result_code = Some(value.to_string()),
        "resultMsg" => *result_msg = Some(value.to_string()),
        "numOfRows" => *num_of_rows = Some(value.to_string()),
        "pageNo" => *page_no = Some(value.to_string()),
        "totalCount" => *total_count = Some(value.to_string()),
        _ => {}
    }
}

fn parse_optional_int<T>(raw: Option<&str>, field: &str) -> Result<Option<T>>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    let Some(s) = raw else {
        return Ok(None);
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parsed = trimmed.parse::<T>().map_err(|err| {
        EgroupError::XmlParse(format!("invalid integer in <{field}> ('{trimmed}'): {err}"))
    })?;
    Ok(Some(parsed))
}

fn append_general_ref(eref: &BytesRef<'_>, out: &mut String) -> Result<()> {
    if let Some(ch) = eref
        .resolve_char_ref()
        .map_err(|err| EgroupError::XmlParse(format!("invalid XML character reference: {err}")))?
    {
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
            return Err(EgroupError::XmlParse(format!(
                "unsupported XML entity '&{other};'"
            )));
        }
    }
    Ok(())
}

fn try_extract_gateway_error(
    xml: &str,
    max_depth: usize,
) -> Option<(String, Option<String>, Option<String>)> {
    if !xml.contains("OpenAPI_ServiceResponse") {
        return None;
    }

    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;

    let mut stack: Vec<StackFrame> = Vec::new();
    let mut is_gateway = false;
    let mut root_closed = false;
    let mut leaf_text = String::new();
    let mut err_msg: Option<String> = None;
    let mut return_auth_msg: Option<String> = None;
    let mut reason_code: Option<String> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if root_closed {
                    return None;
                }
                let tag = e.local_name().as_ref().to_string();
                if let Some(parent) = stack.last_mut() {
                    parent.has_child = true;
                }
                stack.push(StackFrame {
                    tag: tag.clone(),
                    has_child: false,
                });
                if stack.len() > max_depth {
                    return None;
                }
                if stack.len() == 1 {
                    if tag != "OpenAPI_ServiceResponse" {
                        return None;
                    }
                    is_gateway = true;
                }
                leaf_text.clear();
            }
            Ok(Event::Empty(e)) => {
                if stack.is_empty() && e.local_name().as_ref() == "OpenAPI_ServiceResponse" {
                    return Some(("OpenAPI_ServiceResponse".to_string(), None, None));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.has_child = true;
                }
                leaf_text.clear();
            }
            Ok(Event::End(e)) => {
                let end_tag = e.local_name().into_inner();
                let frame = stack.pop()?;
                if frame.tag != end_tag {
                    return None;
                }
                if !frame.has_child {
                    let val = leaf_text.trim().to_string();
                    match frame.tag.as_str() {
                        "errMsg" if !val.is_empty() => err_msg = Some(val),
                        "returnAuthMsg" if !val.is_empty() => return_auth_msg = Some(val),
                        "returnReasonCode" if !val.is_empty() => reason_code = Some(val),
                        _ => {}
                    }
                }
                leaf_text.clear();
                if stack.is_empty() {
                    root_closed = true;
                }
            }
            Ok(Event::Text(e)) => {
                leaf_text.push_str(&e.xml10_content());
            }
            Ok(Event::CData(e)) => {
                leaf_text.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) => {
                if append_general_ref(&e, &mut leaf_text).is_err() {
                    return None;
                }
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_)) => {}
            Ok(Event::Eof) => {
                if !is_gateway || !root_closed || !stack.is_empty() {
                    return None;
                }
                return Some((
                    err_msg.unwrap_or_else(|| "OpenAPI_ServiceResponse".to_string()),
                    return_auth_msg,
                    reason_code,
                ));
            }
            Err(_) => return None,
        }
    }
}

/// Returns `true` when `bytes` begins with an XML byte order mark, XML/UTF-16/UTF-32 preamble,
/// or leading `<` after optional ASCII whitespace.
pub fn looks_like_xml_bytes(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
        || bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
        || bytes.starts_with(&[0xFE, 0xFF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || has_bomless_utf32_signature(bytes)
        || has_bomless_utf16_signature(bytes)
    {
        return true;
    }
    let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    without_bom
        .iter()
        .copied()
        .find(|b| !b.is_ascii_whitespace())
        == Some(b'<')
}

/// Strictly decodes an XML byte stream using BOM, XML declaration `encoding`, and optional HTTP
/// `Content-Type` `charset` metadata without heuristic fallback or lossy substitution.
///
/// Enforces identical semantics across CLI file ingestion, FTC OpenAPI responses, and DART/OpenDART
/// XML parsers:
/// - Rejects UTF-32 BOMs and BOM-less UTF-16/UTF-32 byte streams (per W3C XML 1.0 §4.3.3).
/// - Rejects contradictions between a BOM (`UTF-8`, `UTF-16BE`, `UTF-16LE`) and an explicit XML
///   `encoding="..."` declaration or HTTP `Content-Type` `charset` parameter.
/// - Rejects contradictions between HTTP `Content-Type` `charset` and XML `encoding="..."` when
///   their canonical encodings differ (e.g., `UTF-8` vs `EUC-KR`; `EUC-KR` and `CP949` share the
///   same canonical WHATWG `EUC-KR` decoder and are compatible).
/// - Rejects malformed XML encoding declarations, unsupported labels, and invalid byte sequences.
pub fn decode_xml_bytes_strict(bytes: &[u8], content_type: Option<&str>) -> Result<String> {
    if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) || bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
    {
        return Err(EgroupError::XmlParse(
            "unsupported UTF-32 byte order mark in XML payload".to_string(),
        ));
    }

    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let decoded = std::str::from_utf8(rest).map_err(|_| {
            EgroupError::XmlParse(
                "corrupt or invalid byte sequence for encoding 'UTF-8'".to_string(),
            )
        })?;
        if let Some(raw_xml_enc) = extract_xml_decl_encoding_from_str(decoded)? {
            let parsed = DeclaredLabel::parse(&raw_xml_enc, "XML encoding")?;
            if parsed != DeclaredLabel::Utf8 {
                return Err(EgroupError::XmlParse(format!(
                    "XML encoding declaration '{raw_xml_enc}' conflicts with UTF-8 byte order mark"
                )));
            }
        }
        if let Some(raw_ct) = extract_content_type_charset_strict(content_type)? {
            let parsed = DeclaredLabel::parse(&raw_ct, "Content-Type charset")?;
            if parsed != DeclaredLabel::Utf8 {
                return Err(EgroupError::XmlParse(format!(
                    "Content-Type charset '{raw_ct}' conflicts with UTF-8 byte order mark"
                )));
            }
        }
        return Ok(decoded.to_string());
    }

    if let Some((bom_enc, is_be, rest)) = bytes
        .strip_prefix(&[0xFE, 0xFF])
        .map(|r| (encoding_rs::UTF_16BE, true, r))
        .or_else(|| {
            bytes
                .strip_prefix(&[0xFF, 0xFE])
                .map(|r| (encoding_rs::UTF_16LE, false, r))
        })
    {
        if !rest.len().is_multiple_of(2) {
            return Err(EgroupError::XmlParse(format!(
                "truncated odd-length byte sequence for encoding '{}'",
                bom_enc.name()
            )));
        }
        let (decoded, had_errors) = bom_enc.decode_without_bom_handling(rest);
        if had_errors {
            return Err(EgroupError::XmlParse(format!(
                "corrupt or invalid byte sequence for encoding '{}'",
                bom_enc.name()
            )));
        }
        if let Some(raw_xml_enc) = extract_xml_decl_encoding_from_str(&decoded)? {
            let parsed = DeclaredLabel::parse(&raw_xml_enc, "XML encoding")?;
            if !parsed.matches_utf16_bom(is_be) {
                return Err(EgroupError::XmlParse(format!(
                    "XML encoding declaration '{raw_xml_enc}' conflicts with {} byte order mark",
                    bom_enc.name()
                )));
            }
        }
        if let Some(raw_ct) = extract_content_type_charset_strict(content_type)? {
            let parsed = DeclaredLabel::parse(&raw_ct, "Content-Type charset")?;
            if !parsed.matches_utf16_bom(is_be) {
                return Err(EgroupError::XmlParse(format!(
                    "Content-Type charset '{raw_ct}' conflicts with {} byte order mark",
                    bom_enc.name()
                )));
            }
        }
        return Ok(decoded.into_owned());
    }

    if has_bomless_utf32_signature(bytes) {
        return Err(EgroupError::XmlParse(
            "unsupported UTF-32 XML payload without byte order mark".to_string(),
        ));
    }
    if has_bomless_utf16_signature(bytes) {
        return Err(EgroupError::XmlParse(
            "UTF-16 XML payload missing required byte order mark (BOM)".to_string(),
        ));
    }

    let xml_decl = match extract_xml_decl_encoding_from_bytes(bytes)? {
        Some(raw) => {
            let parsed = DeclaredLabel::parse(&raw, "XML encoding")?;
            let resolved = parsed.into_unbomed_encoding(&raw, "XML encoding")?;
            Some((raw, resolved))
        }
        None => None,
    };

    let ct_decl = match extract_content_type_charset_strict(content_type)? {
        Some(raw) => {
            let parsed = DeclaredLabel::parse(&raw, "Content-Type charset")?;
            let resolved = parsed.into_unbomed_encoding(&raw, "Content-Type charset")?;
            Some((raw, resolved))
        }
        None => None,
    };

    let resolved = match (xml_decl, ct_decl) {
        (Some((xml_raw, xml_enc)), Some((ct_raw, ct_enc))) => {
            if xml_enc != ct_enc {
                return Err(EgroupError::XmlParse(format!(
                    "Content-Type charset '{ct_raw}' conflicts with XML encoding declaration '{xml_raw}'"
                )));
            }
            xml_enc
        }
        (Some((_, xml_enc)), None) => xml_enc,
        (None, Some((_, ct_enc))) => ct_enc,
        (None, None) => ResolvedEncoding::Utf8,
    };

    match resolved {
        ResolvedEncoding::Utf8 => std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| {
            EgroupError::XmlParse(
                "corrupt or invalid byte sequence for encoding 'UTF-8'".to_string(),
            )
        }),
        ResolvedEncoding::UsAscii => {
            if !bytes.is_ascii() {
                return Err(EgroupError::XmlParse(
                    "corrupt or non-ASCII byte sequence for encoding 'US-ASCII'".to_string(),
                ));
            }
            std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| {
                EgroupError::XmlParse(
                    "corrupt or non-ASCII byte sequence for encoding 'US-ASCII'".to_string(),
                )
            })
        }
        ResolvedEncoding::Other(enc) => {
            let (decoded, had_errors) = enc.decode_without_bom_handling(bytes);
            if had_errors {
                return Err(EgroupError::XmlParse(format!(
                    "corrupt or invalid byte sequence for encoding '{}'",
                    enc.name()
                )));
            }
            Ok(decoded.into_owned())
        }
    }
}

fn decode_lossy_for_error(bytes: &[u8], content_type: Option<&str>) -> String {
    if let Ok(strict) = decode_xml_bytes_strict(bytes, content_type) {
        return strict;
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (decoded, _) = encoding_rs::UTF_16BE.decode_without_bom_handling(rest);
        return decoded.into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (decoded, _) = encoding_rs::UTF_16LE.decode_without_bom_handling(rest);
        return decoded.into_owned();
    }
    if let Ok(Some(ct)) = extract_content_type_charset_strict(content_type)
        && let Some(enc) = Encoding::for_label(ct.as_bytes())
        && enc != encoding_rs::REPLACEMENT
    {
        let (decoded, _) = enc.decode_without_bom_handling(bytes);
        return decoded.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeclaredLabel {
    Utf8,
    Utf16Generic,
    Utf16Be,
    Utf16Le,
    Utf32,
    UsAscii,
    SingleOrMultiByte(&'static Encoding),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedEncoding {
    Utf8,
    UsAscii,
    Other(&'static Encoding),
}

impl DeclaredLabel {
    fn parse(raw: &str, kind: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "utf-8" | "utf8" | "unicode-1-1-utf-8" => Ok(Self::Utf8),
            "utf-16" => Ok(Self::Utf16Generic),
            "utf-16be" => Ok(Self::Utf16Be),
            "utf-16le" => Ok(Self::Utf16Le),
            "utf-32" | "utf-32be" | "utf-32le" | "ucs-4" => Ok(Self::Utf32),
            "us-ascii" | "ascii" | "iso-ir-6" | "ansi_x3.4-1968" | "csascii" => Ok(Self::UsAscii),
            "cp949" | "ms949" | "x-windows-949" | "uhc" => {
                Ok(Self::SingleOrMultiByte(encoding_rs::EUC_KR))
            }
            _ => match Encoding::for_label(trimmed.as_bytes()) {
                Some(enc) if enc == encoding_rs::REPLACEMENT => Err(EgroupError::XmlParse(
                    format!("unsupported {kind} '{trimmed}'"),
                )),
                Some(enc) if enc == encoding_rs::UTF_8 => Ok(Self::Utf8),
                Some(enc) if enc == encoding_rs::UTF_16BE => Ok(Self::Utf16Be),
                Some(enc) if enc == encoding_rs::UTF_16LE => Ok(Self::Utf16Le),
                Some(enc) => Ok(Self::SingleOrMultiByte(enc)),
                None => Err(EgroupError::XmlParse(format!(
                    "unsupported {kind} '{trimmed}'"
                ))),
            },
        }
    }

    fn matches_utf16_bom(self, is_be: bool) -> bool {
        matches!(self, Self::Utf16Generic)
            || (is_be && matches!(self, Self::Utf16Be))
            || (!is_be && matches!(self, Self::Utf16Le))
    }

    fn into_unbomed_encoding(self, raw: &str, kind: &str) -> Result<ResolvedEncoding> {
        match self {
            Self::Utf8 => Ok(ResolvedEncoding::Utf8),
            Self::UsAscii => Ok(ResolvedEncoding::UsAscii),
            Self::SingleOrMultiByte(enc) => Ok(ResolvedEncoding::Other(enc)),
            Self::Utf16Generic | Self::Utf16Be | Self::Utf16Le | Self::Utf32 => {
                Err(EgroupError::XmlParse(format!(
                    "{kind} '{raw}' requires a byte order mark or conflicts with un-BOMed byte stream"
                )))
            }
        }
    }
}

fn has_bomless_utf32_signature(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    let is_xml_lead = |b: u8| b == b'<' || b.is_ascii_whitespace();
    (bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 0 && is_xml_lead(bytes[3]))
        || (is_xml_lead(bytes[0]) && bytes[1] == 0 && bytes[2] == 0 && bytes[3] == 0)
}

fn has_bomless_utf16_signature(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    let is_xml_lead = |b: u8| b == b'<' || b.is_ascii_whitespace();
    (bytes[0] == 0 && is_xml_lead(bytes[1]) && bytes[2] == 0 && bytes[3] != 0)
        || (is_xml_lead(bytes[0]) && bytes[1] == 0 && bytes[2] != 0 && bytes[3] == 0)
}

fn extract_xml_decl_encoding_from_bytes(bytes: &[u8]) -> Result<Option<String>> {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let trimmed = &bytes[start..];
    if !trimmed.starts_with(b"<?xml") || !trimmed.get(5).is_some_and(|b| b.is_ascii_whitespace()) {
        return Ok(None);
    }
    let scan_window = &trimmed[..trimmed.len().min(1024)];
    let Some(end) = scan_window.windows(2).position(|w| w == b"?>") else {
        return Err(EgroupError::XmlParse(
            "unterminated XML declaration (missing '?>')".to_string(),
        ));
    };
    let decl_bytes = &scan_window[..end];
    let decl_str = std::str::from_utf8(decl_bytes)
        .map_err(|_| EgroupError::XmlParse("non-ASCII byte inside XML declaration".to_string()))?;
    parse_xml_decl_pseudo_attributes(decl_str)
}

fn extract_xml_decl_encoding_from_str(text: &str) -> Result<Option<String>> {
    let trimmed = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if !trimmed
        .strip_prefix("<?xml")
        .is_some_and(|rest| rest.as_bytes().first().is_some_and(u8::is_ascii_whitespace))
    {
        return Ok(None);
    }
    let scan_len = trimmed
        .char_indices()
        .nth(1024)
        .map_or(trimmed.len(), |(idx, _)| idx);
    let scan_window = &trimmed[..scan_len];
    let Some(end) = scan_window.find("?>") else {
        return Err(EgroupError::XmlParse(
            "unterminated XML declaration (missing '?>')".to_string(),
        ));
    };
    parse_xml_decl_pseudo_attributes(&scan_window[..end])
}

fn parse_xml_decl_pseudo_attributes(decl: &str) -> Result<Option<String>> {
    let mut rest = decl.strip_prefix("<?xml").unwrap_or("").trim();
    let mut found_encoding: Option<String> = None;

    while !rest.is_empty() {
        let name_end = rest
            .find(|ch: char| ch.is_ascii_whitespace() || ch == '=')
            .unwrap_or(rest.len());
        let attr_name = &rest[..name_end];
        if attr_name.is_empty() {
            return Err(EgroupError::XmlParse(
                "malformed pseudo-attribute in XML declaration".to_string(),
            ));
        }
        rest = rest[name_end..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            return Err(EgroupError::XmlParse(format!(
                "missing '=' after '{attr_name}' in XML declaration"
            )));
        };
        rest = after_eq.trim_start();
        let Some(quote) = rest.chars().next().filter(|&c| c == '"' || c == '\'') else {
            return Err(EgroupError::XmlParse(format!(
                "missing quote for '{attr_name}' in XML declaration"
            )));
        };
        rest = &rest[quote.len_utf8()..];
        let Some(close_idx) = rest.find(quote) else {
            return Err(EgroupError::XmlParse(format!(
                "unclosed quote for '{attr_name}' in XML declaration"
            )));
        };
        let val = rest[..close_idx].trim();
        rest = rest[close_idx + quote.len_utf8()..].trim_start();

        if attr_name.eq_ignore_ascii_case("encoding") {
            if attr_name != "encoding" {
                return Err(EgroupError::XmlParse(format!(
                    "invalid XML declaration attribute casing '{attr_name}'; expected 'encoding'"
                )));
            }
            if val.is_empty() {
                return Err(EgroupError::XmlParse(
                    "empty encoding value in XML declaration".to_string(),
                ));
            }
            if found_encoding.is_some() {
                return Err(EgroupError::XmlParse(
                    "duplicate encoding attribute in XML declaration".to_string(),
                ));
            }
            found_encoding = Some(val.to_string());
        }
    }

    Ok(found_encoding)
}

fn extract_content_type_charset_strict(content_type: Option<&str>) -> Result<Option<String>> {
    let Some(ct) = content_type else {
        return Ok(None);
    };
    let mut found: Option<String> = None;
    for part in ct.split(';').skip(1) {
        let trimmed = part.trim();
        if let Some((key, val)) = trimmed.split_once('=')
            && key.trim().eq_ignore_ascii_case("charset")
        {
            let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
            if clean.is_empty() {
                return Err(EgroupError::XmlParse(
                    "empty Content-Type charset parameter".to_string(),
                ));
            }
            if let Some(ref prev) = found
                && !prev.eq_ignore_ascii_case(clean)
            {
                return Err(EgroupError::XmlParse(format!(
                    "conflicting Content-Type charset parameters '{prev}' and '{clean}'"
                )));
            }
            found = Some(clean.to_string());
        }
    }
    Ok(found)
}

fn is_html_content_type(content_type: Option<&str>) -> bool {
    let Some(ct) = content_type else {
        return false;
    };
    let mime = ct.split(';').next().unwrap_or("").trim();
    mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
}

fn looks_like_html(decoded: &str) -> bool {
    let trimmed = decoded.trim_start_matches('\u{feff}').trim_start();
    let bytes = trimmed.as_bytes();
    bytes
        .get(..14)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"<!doctype html"))
        || bytes
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"<html"))
}

fn truncate_for_error(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}
