use crate::error::{EgroupError, Result};
use crate::security::{SecretString, redact_secrets, validate_safe_path};
use crate::xml::{XmlParseLimits, decode_xml_bytes_strict};
use quick_xml::Reader;
use quick_xml::events::{BytesRef, Event};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

const MAX_DART_JSON_BYTES: usize = 64 * 1024 * 1024; // 64 MiB
const DEFAULT_CORP_CODE_XML_MAX_BYTES: usize = 64 * 1024 * 1024; // 64 MiB

const CORP_FORM_TOKENS: &[&str] = &[
    "주식회사",
    "(주)",
    "（주）",
    "㈜",
    "유한회사",
    "(유)",
    "（유）",
    "㈲",
    "유한책임회사",
    "합명회사",
    "합자회사",
    "사단법인",
    "(사)",
    "재단법인",
    "(재)",
    "농업회사법인",
    "어업회사법인",
];

/// Normalizes a Korean corporate registration number (`jurirno` / `jurir_no`) into 13 ASCII digits.
///
/// - Strips `-` and all ASCII/Unicode whitespace (`ch.is_whitespace()`).
/// - Rejects any non-ASCII-digit character (including full-width digits).
/// - Requires exact length 13 while preserving leading zeros (e.g., `"0012345678901"`).
pub fn normalize_jurir_no(raw: &str) -> Result<String> {
    normalize_fixed_ascii_digits(raw, 13, "jurir_no")
}

/// Normalizes a Korean business registration number (`bizrno` / `bizr_no`) into 10 ASCII digits.
///
/// **Comparison / diagnostic helper ONLY — NEVER use as a join key.**
pub fn normalize_bizr_no(raw: &str) -> Result<String> {
    normalize_fixed_ascii_digits(raw, 10, "bizr_no")
}

fn normalize_fixed_ascii_digits(raw: &str, expected_len: usize, field: &str) -> Result<String> {
    let mut digits = String::with_capacity(expected_len);
    for ch in raw.chars() {
        if ch == '-' || ch.is_whitespace() {
            continue;
        }
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else {
            return Err(EgroupError::InvalidInput {
                field: field.to_string(),
                reason: format!("contains invalid non-ASCII-digit character '{ch}'"),
            });
        }
    }

    if digits.len() != expected_len {
        return Err(EgroupError::InvalidInput {
            field: field.to_string(),
            reason: format!(
                "must contain exactly {expected_len} ASCII digits (got {})",
                digits.len()
            ),
        });
    }

    Ok(digits)
}

/// Normalizes a corporate name for comparison and diagnostic notes ONLY.
///
/// **NEVER use `normalize_corp_name` as a join key.** Corporate-name auto-joins are forbidden
/// because homonymous entities (`동명이인함정`) share identical names across distinct `jurir_no`.
pub fn normalize_corp_name(raw: &str) -> String {
    let mut compacted: String = raw
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();

    loop {
        let mut changed = false;
        for token in CORP_FORM_TOKENS {
            if let Some(rest) = compacted.strip_prefix(token) {
                compacted = rest.to_string();
                changed = true;
            }
            if let Some(rest) = compacted.strip_suffix(token) {
                compacted = rest.to_string();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    compacted
}

/// OpenDART `company.json` record with lossless raw string fields.
///
/// `corp_code` and `corp_name` are required so OpenDART error payloads (`{"status":"013",...}`)
/// can never deserialize into a valid company record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DartCompanyRecord {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    pub corp_code: String,
    pub corp_name: String,
    #[serde(default)]
    pub corp_name_eng: Option<String>,
    #[serde(default)]
    pub stock_name: Option<String>,
    #[serde(default)]
    pub stock_code: Option<String>,
    #[serde(default)]
    pub ceo_nm: Option<String>,
    #[serde(default)]
    pub corp_cls: Option<String>,
    #[serde(default)]
    pub jurir_no: Option<String>,
    #[serde(default)]
    pub bizr_no: Option<String>,
    #[serde(default)]
    pub adres: Option<String>,
    #[serde(default)]
    pub hm_url: Option<String>,
    #[serde(default)]
    pub ir_url: Option<String>,
    #[serde(default)]
    pub phn_no: Option<String>,
    #[serde(default)]
    pub fax_no: Option<String>,
    #[serde(default)]
    pub induty_code: Option<String>,
    #[serde(default)]
    pub est_dt: Option<String>,
    #[serde(default)]
    pub acc_mt: Option<String>,
}

/// OpenDART `CORPCODE.xml` master entry.
///
/// Note: OpenDART `corpCode.xml` NEVER includes `jurir_no` (corporate registration number).
/// This struct intentionally omits `jurir_no` so `corpCode.xml` cannot be assumed or used
/// for `jurir_no` joins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CorpCodeEntry {
    pub corp_code: String,
    pub corp_name: String,
    #[serde(default)]
    pub corp_eng_name: Option<String>,
    #[serde(default)]
    pub stock_code: Option<String>,
    #[serde(default)]
    pub modify_date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum JoinStatus {
    MatchedExact,
    MatchedRenamed,
    AmbiguousDuplicate,
    Unmatched,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DartJoinRow {
    pub ftc_jurirno_raw: Option<String>,
    pub ftc_jurirno_field: Option<String>,
    pub normalized_jurirno: Option<String>,
    pub ftc_name: Option<String>,
    pub unity_grup_code: Option<String>,
    pub unity_grup_nm: Option<String>,
    pub ftc_bizrno: Option<String>,
    pub status: JoinStatus,
    pub matched_dart_records: Vec<DartCompanyRecord>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DartJoinReport {
    pub total_ftc_records: usize,
    pub matched_exact_count: usize,
    pub matched_renamed_count: usize,
    pub ambiguous_duplicate_count: usize,
    pub unmatched_count: usize,
    pub invalid_dart_jurir_count: usize,
    pub warnings: Vec<String>,
    pub rows: Vec<DartJoinRow>,
}

/// Safely loads `DartCompanyRecord` items from a JSON file inside `workspace_root`.
///
/// Enforces `validate_safe_path(workspace_root, path)` prior to any filesystem read.
/// Supports a single `company.json` object, a JSON array `[...]`, or `{"companies": [...]}`.
pub fn load_dart_companies_from_path(
    workspace_root: &Path,
    path: &Path,
) -> Result<Vec<DartCompanyRecord>> {
    let safe_path = validate_safe_path(workspace_root, path)?;
    let meta = std::fs::metadata(&safe_path).map_err(|err| EgroupError::InvalidInput {
        field: "dart_input".to_string(),
        reason: format!("failed to access DART JSON input: {err}"),
    })?;
    if !meta.is_file() {
        return Err(EgroupError::InvalidInput {
            field: "dart_input".to_string(),
            reason: "DART JSON path is not a regular file".to_string(),
        });
    }
    let file_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if file_len > MAX_DART_JSON_BYTES {
        return Err(EgroupError::ResponseTooLarge {
            limit: MAX_DART_JSON_BYTES,
            actual: file_len,
        });
    }

    let bytes = std::fs::read(&safe_path).map_err(|err| EgroupError::InvalidInput {
        field: "dart_input".to_string(),
        reason: format!("failed to read DART JSON input: {err}"),
    })?;
    parse_dart_companies_json(&bytes)
}

/// Parses OpenDART company JSON bytes supporting single `company.json`, `[...]`, and `{"companies": [...]}`.
///
/// Rejects OpenDART error JSONs (`status != "000"`) with `EgroupError::ServiceXmlError`.
pub fn parse_dart_companies_json(bytes: &[u8]) -> Result<Vec<DartCompanyRecord>> {
    let trimmed_bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if trimmed_bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(EgroupError::InvalidInput {
            field: "dart_input".to_string(),
            reason: "DART JSON input is empty".to_string(),
        });
    }

    let value: Value =
        serde_json::from_slice(trimmed_bytes).map_err(|err| EgroupError::InvalidInput {
            field: "dart_input".to_string(),
            reason: format!("invalid DART JSON: {err}"),
        })?;

    match value {
        Value::Array(items) => parse_company_array(items),
        Value::Object(map) => {
            if let Some(status) = map.get("status").and_then(Value::as_str)
                && status.trim() != "000"
            {
                let msg = map
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                return Err(EgroupError::ServiceXmlError {
                    result_code: status.trim().to_string(),
                    result_msg: msg,
                });
            }

            if let Some(companies_val) = map.get("companies") {
                let Value::Array(items) = companies_val else {
                    return Err(EgroupError::InvalidInput {
                        field: "dart_input".to_string(),
                        reason: "'companies' field must be a JSON array".to_string(),
                    });
                };
                return parse_company_array(items.clone());
            }

            let record = parse_single_company_value(Value::Object(map))?;
            Ok(vec![record])
        }
        _ => Err(EgroupError::InvalidInput {
            field: "dart_input".to_string(),
            reason: "DART JSON must be an object, array, or {\"companies\": [...]} bundle"
                .to_string(),
        }),
    }
}

fn parse_company_array(items: Vec<Value>) -> Result<Vec<DartCompanyRecord>> {
    let mut records = Vec::with_capacity(items.len());
    for item in items {
        if let Value::Object(ref map) = item
            && let Some(status) = map.get("status").and_then(Value::as_str)
            && status.trim() != "000"
        {
            let msg = map
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            return Err(EgroupError::ServiceXmlError {
                result_code: status.trim().to_string(),
                result_msg: msg,
            });
        }
        records.push(parse_single_company_value(item)?);
    }
    Ok(records)
}

fn parse_single_company_value(value: Value) -> Result<DartCompanyRecord> {
    let record: DartCompanyRecord =
        serde_json::from_value(value).map_err(|err| EgroupError::InvalidInput {
            field: "dart_input".to_string(),
            reason: format!("invalid DART company record: {err}"),
        })?;
    if record.corp_code.trim().is_empty() || record.corp_name.trim().is_empty() {
        return Err(EgroupError::InvalidInput {
            field: "dart_input".to_string(),
            reason: "DART company record missing non-empty corp_code or corp_name".to_string(),
        });
    }
    Ok(record)
}

/// Parses OpenDART `CORPCODE.xml` bytes into `CorpCodeEntry` items.
///
/// Note: `corpCode.xml` never contains `jurir_no`. Error payloads (`<result><status>100</status>...`)
/// return `EgroupError::ServiceXmlError`.
pub fn parse_corp_code_xml(bytes: &[u8]) -> Result<Vec<CorpCodeEntry>> {
    parse_corp_code_xml_with_secrets(bytes, &[])
}

pub fn parse_corp_code_xml_with_secrets(
    bytes: &[u8],
    secrets: &[&SecretString],
) -> Result<Vec<CorpCodeEntry>> {
    let limits = XmlParseLimits {
        max_bytes: DEFAULT_CORP_CODE_XML_MAX_BYTES,
        max_depth: 64,
    };
    parse_corp_code_xml_with_limits(bytes, &limits, secrets)
}

pub fn parse_corp_code_xml_with_limits(
    bytes: &[u8],
    limits: &XmlParseLimits,
    secrets: &[&SecretString],
) -> Result<Vec<CorpCodeEntry>> {
    if bytes.len() > limits.max_bytes {
        return Err(EgroupError::ResponseTooLarge {
            limit: limits.max_bytes,
            actual: bytes.len(),
        });
    }
    if bytes.is_empty() {
        return Err(EgroupError::XmlParse(
            "empty CORPCODE.xml payload".to_string(),
        ));
    }

    let decoded = decode_xml_bytes_strict(bytes, None).map_err(|err| match err {
        EgroupError::XmlParse(msg) => EgroupError::XmlParse(redact_secrets(&msg, secrets)),
        other => other,
    })?;
    if looks_like_html(&decoded) {
        return Err(EgroupError::XmlParse(
            "received HTML document instead of CORPCODE.xml".to_string(),
        ));
    }

    let mut reader = Reader::from_str(&decoded);
    reader.config_mut().check_end_names = true;

    let mut stack: Vec<StackFrame> = Vec::new();
    let mut root_closed = false;
    let mut saw_root = false;

    let mut status: Option<String> = None;
    let mut message: Option<String> = None;

    let mut in_list = false;
    let mut cur_corp_code: Option<String> = None;
    let mut cur_corp_name: Option<String> = None;
    let mut cur_corp_eng_name: Option<String> = None;
    let mut cur_stock_code: Option<String> = None;
    let mut cur_modify_date: Option<String> = None;
    let mut entries: Vec<CorpCodeEntry> = Vec::new();
    let mut leaf_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if root_closed {
                    return Err(EgroupError::XmlParse(
                        "unexpected trailing XML content after <result>".to_string(),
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
                    if tag != "result" {
                        return Err(EgroupError::XmlParse(format!(
                            "unexpected CORPCODE.xml root <{tag}>; expected <result>"
                        )));
                    }
                    saw_root = true;
                } else if stack.len() == 2 && tag == "list" {
                    in_list = true;
                    cur_corp_code = None;
                    cur_corp_name = None;
                    cur_corp_eng_name = None;
                    cur_stock_code = None;
                    cur_modify_date = None;
                }
            }
            Ok(Event::Empty(e)) => {
                if root_closed {
                    return Err(EgroupError::XmlParse(
                        "unexpected trailing XML content after <result>".to_string(),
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
                    if tag != "result" {
                        return Err(EgroupError::XmlParse(format!(
                            "unexpected CORPCODE.xml root <{tag}>; expected <result>"
                        )));
                    }
                    saw_root = true;
                    root_closed = true;
                } else if in_list && stack.len() == 2 && stack[1].tag == "list" {
                    record_list_field(
                        tag,
                        "",
                        &mut cur_corp_code,
                        &mut cur_corp_name,
                        &mut cur_corp_eng_name,
                        &mut cur_stock_code,
                        &mut cur_modify_date,
                    );
                } else if stack.len() == 1 {
                    if tag == "status" {
                        status = Some(String::new());
                    } else if tag == "message" {
                        message = Some(String::new());
                    } else if tag == "list" {
                        return Err(EgroupError::XmlParse(
                            "CORPCODE.xml <list/> entry missing required <corp_code> and <corp_name>"
                                .to_string(),
                        ));
                    }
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

                if in_list && current_depth == 2 && frame.tag == "list" {
                    in_list = false;
                    let code = cur_corp_code.take().unwrap_or_default();
                    let name = cur_corp_name.take().unwrap_or_default();
                    if code.is_empty() || name.is_empty() {
                        return Err(EgroupError::XmlParse(
                            "CORPCODE.xml <list> entry missing required <corp_code> or <corp_name>"
                                .to_string(),
                        ));
                    }
                    entries.push(CorpCodeEntry {
                        corp_code: code,
                        corp_name: name,
                        corp_eng_name: cur_corp_eng_name.take(),
                        stock_code: cur_stock_code.take(),
                        modify_date: cur_modify_date.take(),
                    });
                } else if in_list && current_depth == 3 && !frame.has_child {
                    record_list_field(
                        frame.tag.as_str(),
                        &leaf_text,
                        &mut cur_corp_code,
                        &mut cur_corp_name,
                        &mut cur_corp_eng_name,
                        &mut cur_stock_code,
                        &mut cur_modify_date,
                    );
                } else if current_depth == 2 && !frame.has_child {
                    if frame.tag == "status" {
                        status = Some(leaf_text.trim().to_string());
                    } else if frame.tag == "message" {
                        message = Some(leaf_text.trim().to_string());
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
                append_general_ref(&e, &mut leaf_text, secrets)?;
            }
            Ok(Event::DocType(e)) => {
                let dt = e.xml10_content();
                if dt.trim_start().to_ascii_lowercase().starts_with("html") {
                    return Err(EgroupError::XmlParse(
                        "received HTML DOCTYPE instead of CORPCODE.xml".to_string(),
                    ));
                }
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_)) => {}
            Ok(Event::Eof) => {
                if !saw_root || !root_closed || !stack.is_empty() {
                    return Err(EgroupError::XmlParse(
                        "unexpected EOF or unclosed XML element in CORPCODE.xml".to_string(),
                    ));
                }
                break;
            }
            Err(err) => {
                return Err(EgroupError::XmlParse(format!(
                    "malformed CORPCODE.xml: {}",
                    redact_secrets(&err.to_string(), secrets)
                )));
            }
        }
    }

    if let Some(code) = status
        && code != "000"
    {
        return Err(EgroupError::ServiceXmlError {
            result_code: redact_secrets(&code, secrets),
            result_msg: redact_secrets(message.as_deref().unwrap_or(""), secrets),
        });
    }

    Ok(entries)
}

fn record_list_field(
    tag: &str,
    raw_value: &str,
    corp_code: &mut Option<String>,
    corp_name: &mut Option<String>,
    corp_eng_name: &mut Option<String>,
    stock_code: &mut Option<String>,
    modify_date: &mut Option<String>,
) {
    let trimmed = raw_value.trim();
    let non_empty = (!trimmed.is_empty()).then(|| trimmed.to_string());
    match tag {
        "corp_code" => *corp_code = non_empty,
        "corp_name" => *corp_name = non_empty,
        "corp_eng_name" => *corp_eng_name = non_empty,
        "stock_code" => *stock_code = non_empty,
        "modify_date" => *modify_date = non_empty,
        _ => {}
    }
}

#[derive(Debug, Clone)]
struct StackFrame {
    tag: String,
    has_child: bool,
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

pub(crate) fn looks_like_html(decoded: &str) -> bool {
    let trimmed = decoded.trim_start_matches('\u{feff}').trim_start();
    let bytes = trimmed.as_bytes();
    bytes
        .get(..14)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"<!doctype html"))
        || bytes
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"<html"))
}

/// Joins FTC OpenAPI records against OpenDART `company.json` records strictly on
/// normalized 13-digit corporate registration numbers (`jurirno` <-> `jurir_no`).
///
/// - **NEVER** auto-joins by corporate name (`corp_name` / `entrprsNm`).
/// - For Op 16 subsidiary rows (`cdpnyJurirno`, `cdpnyNm`, `hldcpSeNm`, `parentJurirno`), uses
///   `cdpnyJurirno` strictly and never falls back to holding company `jurirno` or `parentJurirno`.
/// - Keeps `unityGrupNm` separate from `ftc_name` so Op 15 (`holdingGenFinCompSttusListApi`)
///   does not spuriously trigger `MatchedRenamed`.
/// - Explicitly classifies `MatchedExact`, `MatchedRenamed` (`상호변경`),
///   `AmbiguousDuplicate`, and `Unmatched`.
pub fn join_ftc_with_dart(
    ftc_records: &[BTreeMap<String, String>],
    dart_companies: &[DartCompanyRecord],
) -> DartJoinReport {
    let mut jurir_index: BTreeMap<String, Vec<DartCompanyRecord>> = BTreeMap::new();
    let mut name_diag_index: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut invalid_dart_jurir_count = 0usize;
    let mut warnings = Vec::new();

    for rec in dart_companies {
        let norm_name = normalize_corp_name(&rec.corp_name);
        if !norm_name.is_empty() {
            name_diag_index
                .entry(norm_name)
                .or_default()
                .push(rec.corp_code.clone());
        }

        let raw_jurir = rec
            .jurir_no
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match raw_jurir {
            Some(raw) => match normalize_jurir_no(raw) {
                Ok(norm) => {
                    jurir_index.entry(norm).or_default().push(rec.clone());
                }
                Err(err) => {
                    invalid_dart_jurir_count += 1;
                    warnings.push(format!(
                        "DART record corp_code='{}' skipped from join index: invalid jurir_no ({err})",
                        rec.corp_code
                    ));
                }
            },
            None => {
                invalid_dart_jurir_count += 1;
                warnings.push(format!(
                    "DART record corp_code='{}' skipped from join index: missing jurir_no",
                    rec.corp_code
                ));
            }
        }
    }

    let mut rows = Vec::with_capacity(ftc_records.len());
    let mut matched_exact_count = 0usize;
    let mut matched_renamed_count = 0usize;
    let mut ambiguous_duplicate_count = 0usize;
    let mut unmatched_count = 0usize;

    for ftc in ftc_records {
        let (ftc_jurirno_field, ftc_jurirno_raw) = extract_ftc_jurirno(ftc);
        let ftc_name = extract_ftc_name(ftc, ftc_jurirno_field.as_deref());
        let unity_grup_code = non_empty_trimmed(ftc, "unityGrupCode");
        let unity_grup_nm = non_empty_trimmed(ftc, "unityGrupNm");
        let ftc_bizrno = non_empty_trimmed(ftc, "bizrno");

        let diag_candidates_note = ftc_name
            .as_deref()
            .map(normalize_corp_name)
            .filter(|n| !n.is_empty())
            .and_then(|norm| name_diag_index.get(&norm))
            .filter(|codes| !codes.is_empty())
            .map(|codes| {
                let joined_codes: Vec<String> =
                    codes.iter().map(|c| format!("corp_code={c}")).collect();
                format!(
                    "; auto-join by corporate name disabled; non-joined name candidate(s): {}",
                    joined_codes.join(", ")
                )
            })
            .unwrap_or_default();

        let (normalized_jurirno, status, matched_dart_records, note) = match ftc_jurirno_raw
            .as_deref()
        {
            None => (
                None,
                JoinStatus::Unmatched,
                Vec::new(),
                format!("missing FTC jurirno/cdpnyJurirno{diag_candidates_note}"),
            ),
            Some(raw) if raw.trim().is_empty() => (
                None,
                JoinStatus::Unmatched,
                Vec::new(),
                format!(
                    "empty FTC {}{diag_candidates_note}",
                    ftc_jurirno_field.as_deref().unwrap_or("jurirno")
                ),
            ),
            Some(raw) => match normalize_jurir_no(raw) {
                Err(err) => (
                    None,
                    JoinStatus::Unmatched,
                    Vec::new(),
                    format!(
                        "invalid FTC {}: {err}{diag_candidates_note}",
                        ftc_jurirno_field.as_deref().unwrap_or("jurirno")
                    ),
                ),
                Ok(norm_jurir) => match jurir_index.get(&norm_jurir) {
                    None => (
                        Some(norm_jurir.clone()),
                        JoinStatus::Unmatched,
                        Vec::new(),
                        format!("no DART match for jurir_no={norm_jurir}{diag_candidates_note}"),
                    ),
                    Some(matches) if matches.len() > 1 => {
                        let codes: Vec<&str> =
                            matches.iter().map(|m| m.corp_code.as_str()).collect();
                        (
                            Some(norm_jurir.clone()),
                            JoinStatus::AmbiguousDuplicate,
                            matches.clone(),
                            format!(
                                "ambiguous duplicate: {} DART records match normalized jurir_no '{norm_jurir}' (corp_codes: {})",
                                matches.len(),
                                codes.join(", ")
                            ),
                        )
                    }
                    Some(matches) => {
                        let dart = &matches[0];
                        let ftc_norm_name = ftc_name
                            .as_deref()
                            .map(normalize_corp_name)
                            .filter(|s| !s.is_empty());
                        let dart_norm_name =
                            Some(normalize_corp_name(&dart.corp_name)).filter(|s| !s.is_empty());

                        match (ftc_norm_name, dart_norm_name, ftc_name.as_deref()) {
                            (Some(f_norm), Some(d_norm), Some(f_raw)) if f_norm != d_norm => (
                                Some(norm_jurir.clone()),
                                JoinStatus::MatchedRenamed,
                                matches.clone(),
                                format!(
                                    "상호변경: normalized jurir_no '{norm_jurir}' matched, FTC name '{f_raw}' != DART name '{}'",
                                    dart.corp_name
                                ),
                            ),
                            (Some(_), Some(_), _) => (
                                Some(norm_jurir.clone()),
                                JoinStatus::MatchedExact,
                                matches.clone(),
                                format!(
                                    "matched exactly on normalized jurir_no '{norm_jurir}' and corporate name"
                                ),
                            ),
                            _ => (
                                Some(norm_jurir.clone()),
                                JoinStatus::MatchedExact,
                                matches.clone(),
                                format!(
                                    "matched on normalized jurir_no '{norm_jurir}'; FTC corporate name unavailable for rename check"
                                ),
                            ),
                        }
                    }
                },
            },
        };

        match status {
            JoinStatus::MatchedExact => matched_exact_count += 1,
            JoinStatus::MatchedRenamed => matched_renamed_count += 1,
            JoinStatus::AmbiguousDuplicate => ambiguous_duplicate_count += 1,
            JoinStatus::Unmatched => unmatched_count += 1,
        }

        rows.push(DartJoinRow {
            ftc_jurirno_raw,
            ftc_jurirno_field,
            normalized_jurirno,
            ftc_name,
            unity_grup_code,
            unity_grup_nm,
            ftc_bizrno,
            status,
            matched_dart_records,
            note,
        });
    }

    DartJoinReport {
        total_ftc_records: ftc_records.len(),
        matched_exact_count,
        matched_renamed_count,
        ambiguous_duplicate_count,
        unmatched_count,
        invalid_dart_jurir_count,
        warnings,
        rows,
    }
}

fn non_empty_trimmed(record: &BTreeMap<String, String>, key: &str) -> Option<String> {
    record
        .get(key)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn is_op16_subsidiary_row(record: &BTreeMap<String, String>) -> bool {
    record.contains_key("cdpnyJurirno")
        || record.contains_key("cdpnyNm")
        || record.contains_key("hldcpSeNm")
        || record.contains_key("parentJurirno")
}

fn extract_ftc_jurirno(record: &BTreeMap<String, String>) -> (Option<String>, Option<String>) {
    if let Some(val) = record.get("cdpnyJurirno") {
        return (Some("cdpnyJurirno".to_string()), Some(val.clone()));
    }
    if is_op16_subsidiary_row(record) {
        return (None, None);
    }
    if let Some(val) = record.get("jurirno") {
        return (Some("jurirno".to_string()), Some(val.clone()));
    }
    (None, None)
}

fn extract_ftc_name(
    record: &BTreeMap<String, String>,
    jurirno_field: Option<&str>,
) -> Option<String> {
    let keys: &[&str] = if jurirno_field == Some("cdpnyJurirno") || is_op16_subsidiary_row(record) {
        &["cdpnyNm", "entrprsNm", "repreCmpny"]
    } else {
        &["entrprsNm", "cdpnyNm", "repreCmpny"]
    };

    for key in keys {
        if let Some(val) = non_empty_trimmed(record, key) {
            return Some(val);
        }
    }
    None
}
