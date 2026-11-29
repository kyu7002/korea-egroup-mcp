use crate::dart::{CorpCodeEntry, DartCompanyRecord, DartJoinReport, JoinStatus};
use crate::error::{EgroupError, Result};
use crate::pagination::PaginatedResult;
use crate::provenance::{Provenance, utc_now_rfc3339};
use crate::registry::{OperationId, OperationSpec, ParamKind, ParamRule, all_operations};
use crate::security::{SecretString, redact_json_value, redact_secrets};
use crate::xml::parse_korean_decimal;
use clap::ValueEnum;
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Json,
    Jsonl,
    Csv,
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Json => "json",
            Self::Jsonl => "jsonl",
            Self::Csv => "csv",
        };
        f.write_str(s)
    }
}

impl FromStr for OutputFormat {
    type Err = EgroupError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "jsonl" => Ok(Self::Jsonl),
            "csv" => Ok(Self::Csv),
            other => Err(EgroupError::InvalidInput {
                field: "format".to_string(),
                reason: format!(
                    "unsupported output format '{other}'; expected json, jsonl, or csv"
                ),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParamRuleMetadata {
    pub name: String,
    pub kind: String,
}

impl From<&ParamRule> for ParamRuleMetadata {
    fn from(rule: &ParamRule) -> Self {
        let kind = match rule.kind {
            ParamKind::YearMonth => "YearMonth (YYYYMM)",
            ParamKind::Year => "Year (YYYY)",
            ParamKind::DateYyyyMmDd => "Date (YYYYMMDD)",
            ParamKind::UnityGrupCode => "UnityGrupCode (8-char)",
            ParamKind::Jurirno => "Jurirno (13 digits)",
            ParamKind::Bizrno => "Bizrno (10 digits)",
            ParamKind::JobSeCode => "JobSeCode (0001|0003)",
        };
        Self {
            name: rule.name.to_string(),
            kind: kind.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationMetadata {
    pub id: OperationId,
    pub data_id: String,
    pub service_path: String,
    pub operation_path: String,
    pub service_key_param: String,
    pub root_tag: String,
    pub item_tag: String,
    pub required_params: Vec<ParamRuleMetadata>,
    pub optional_params: Vec<ParamRuleMetadata>,
    pub schedule_note: String,
    pub unit_note: Option<String>,
    pub availability_cutoff: Option<String>,
    pub legacy_name_note: Option<String>,
}

impl From<&OperationSpec> for OperationMetadata {
    fn from(spec: &OperationSpec) -> Self {
        Self {
            id: spec.id,
            data_id: spec.data_id.to_string(),
            service_path: spec.service_path.to_string(),
            operation_path: spec.operation_path.to_string(),
            service_key_param: spec.service_key_param.to_string(),
            root_tag: spec.root_tag.to_string(),
            item_tag: spec.item_tag.to_string(),
            required_params: spec
                .required_params
                .iter()
                .map(ParamRuleMetadata::from)
                .collect(),
            optional_params: spec
                .optional_params
                .iter()
                .map(ParamRuleMetadata::from)
                .collect(),
            schedule_note: spec.schedule_note.to_string(),
            unit_note: spec.unit_note.map(ToString::to_string),
            availability_cutoff: spec.availability_cutoff.map(ToString::to_string),
            legacy_name_note: spec.legacy_name_note.map(ToString::to_string),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationsOutput {
    pub operations: Vec<OperationMetadata>,
    pub count: usize,
}

/// Neutralizes CSV/spreadsheet formula injection payloads while preserving legitimate
/// pure negative numbers (e.g., `"-1234"`, `"-12.34"`, `"-9,876.50"`, `"-1,234"`) and
/// standalone `"-"`.
pub fn sanitize_csv_cell(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }

    if let Some(first_ch) = raw.chars().next()
        && ((first_ch as u32) < 0x20 || matches!(first_ch, '=' | '+' | '@'))
    {
        return format!("'{raw}");
    }

    let trimmed_start = raw.trim_start();
    if trimmed_start.starts_with(['=', '+', '@']) {
        return format!("'{raw}");
    }

    if trimmed_start.starts_with('-') {
        if raw == "-" || is_pure_negative_number(raw) {
            return raw.to_string();
        }
        return format!("'{raw}");
    }

    raw.to_string()
}

fn is_pure_negative_number(raw: &str) -> bool {
    if raw != raw.trim() || raw.len() <= 1 || !raw.starts_with('-') {
        return false;
    }
    let rest = &raw[1..];
    if !rest.as_bytes()[0].is_ascii_digit() {
        return false;
    }
    if !rest
        .bytes()
        .all(|b| b.is_ascii_digit() || b == b',' || b == b'.')
    {
        return false;
    }
    matches!(parse_korean_decimal(raw), Ok(Some(_)))
}

pub fn format_operations(format: OutputFormat, secrets: &[&SecretString]) -> Result<String> {
    let operations: Vec<OperationMetadata> = all_operations()
        .iter()
        .map(OperationMetadata::from)
        .collect();
    let count = operations.len();

    match format {
        OutputFormat::Json => {
            let payload = OperationsOutput { operations, count };
            serialize_json_pretty_redacted(&payload, "operations", secrets)
        }
        OutputFormat::Jsonl => {
            let mut lines = Vec::with_capacity(operations.len());
            for op in &operations {
                lines.push(serialize_json_line_redacted(op, "operations", secrets)?);
            }
            Ok(lines.join("\n"))
        }
        OutputFormat::Csv => {
            let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
            write_csv_record(
                &mut writer,
                &[
                    "id",
                    "data_id",
                    "service_path",
                    "operation_path",
                    "service_key_param",
                    "root_tag",
                    "item_tag",
                    "required_params",
                    "optional_params",
                    "schedule_note",
                    "unit_note",
                    "availability_cutoff",
                    "legacy_name_note",
                ],
                secrets,
            )?;
            for op in &operations {
                let req = op
                    .required_params
                    .iter()
                    .map(|p| format!("{}:{}", p.name, p.kind))
                    .collect::<Vec<_>>()
                    .join("; ");
                let opt = op
                    .optional_params
                    .iter()
                    .map(|p| format!("{}:{}", p.name, p.kind))
                    .collect::<Vec<_>>()
                    .join("; ");
                let id_str = op.id.as_str();
                write_csv_record(
                    &mut writer,
                    &[
                        id_str,
                        &op.data_id,
                        &op.service_path,
                        &op.operation_path,
                        &op.service_key_param,
                        &op.root_tag,
                        &op.item_tag,
                        &req,
                        &opt,
                        &op.schedule_note,
                        op.unit_note.as_deref().unwrap_or(""),
                        op.availability_cutoff.as_deref().unwrap_or(""),
                        op.legacy_name_note.as_deref().unwrap_or(""),
                    ],
                    secrets,
                )?;
            }
            finish_csv_writer(writer)
        }
    }
}

#[derive(Debug, Serialize)]
struct PaginatedResultJson<'a> {
    operation: OperationId,
    items: &'a [BTreeMap<String, String>],
    pages_fetched: usize,
    reported_total_count: Option<u64>,
    warnings: &'a [String],
    provenance: &'a Provenance,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    parsed_decimals: Vec<BTreeMap<String, Decimal>>,
}

#[derive(Debug, Serialize)]
struct JsonlProvenanceLine<'a> {
    record_type: &'static str,
    provenance: &'a Provenance,
    warnings: &'a [String],
}

#[derive(Debug, Serialize)]
struct JsonlItemLine<'a> {
    record_type: &'static str,
    operation: OperationId,
    data_id: &'a str,
    item: &'a BTreeMap<String, String>,
}

pub fn format_paginated_result(
    result: &PaginatedResult,
    format: OutputFormat,
    secrets: &[&SecretString],
) -> Result<String> {
    match format {
        OutputFormat::Json => {
            let parsed_decimals = extract_parsed_decimals_for_items(&result.items);
            let payload = PaginatedResultJson {
                operation: result.operation,
                items: &result.items,
                pages_fetched: result.pages_fetched,
                reported_total_count: result.reported_total_count,
                warnings: &result.warnings,
                provenance: &result.provenance,
                parsed_decimals,
            };
            serialize_json_pretty_redacted(&payload, "paginated_result", secrets)
        }
        OutputFormat::Jsonl => {
            let mut lines = Vec::with_capacity(result.items.len() + 1);
            let prov_line = JsonlProvenanceLine {
                record_type: "provenance",
                provenance: &result.provenance,
                warnings: &result.warnings,
            };
            lines.push(serialize_json_line_redacted(
                &prov_line,
                "paginated_result",
                secrets,
            )?);
            for item in &result.items {
                let item_line = JsonlItemLine {
                    record_type: "item",
                    operation: result.operation,
                    data_id: &result.provenance.data_id,
                    item,
                };
                lines.push(serialize_json_line_redacted(
                    &item_line,
                    "paginated_result",
                    secrets,
                )?);
            }
            Ok(lines.join("\n"))
        }
        OutputFormat::Csv => format_paginated_csv(result, secrets),
    }
}

fn format_paginated_csv(result: &PaginatedResult, secrets: &[&SecretString]) -> Result<String> {
    let mut item_keys = BTreeSet::new();
    for item in &result.items {
        for key in item.keys() {
            item_keys.insert(key.clone());
        }
    }

    let prov_headers = [
        "_operation",
        "_data_id",
        "_requested_period",
        "_fetched_at_utc",
        "_pages_fetched",
        "_reported_total_count",
        "_unit_note",
        "_warnings",
    ];

    let mut headers: Vec<String> = item_keys.iter().cloned().collect();
    for h in prov_headers {
        headers.push(h.to_string());
    }

    let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    write_csv_record(&mut writer, &header_refs, secrets)?;

    let op_str = result.operation.as_str();
    let data_id = result.provenance.data_id.as_str();
    let requested_period = result.provenance.requested_period.as_deref().unwrap_or("");
    let fetched_at = result.provenance.fetched_at_utc.as_str();
    let pages_fetched = result.pages_fetched.to_string();
    let total_count = result
        .reported_total_count
        .map(|v| v.to_string())
        .unwrap_or_default();
    let unit_note = result.provenance.unit_note.as_deref().unwrap_or("");
    let warnings = result.warnings.join(" | ");

    for item in &result.items {
        let mut row: Vec<String> = Vec::with_capacity(headers.len());
        for key in &item_keys {
            let val = item.get(key).map(String::as_str).unwrap_or("");
            row.push(val.to_string());
        }
        row.push(op_str.to_string());
        row.push(data_id.to_string());
        row.push(requested_period.to_string());
        row.push(fetched_at.to_string());
        row.push(pages_fetched.clone());
        row.push(total_count.clone());
        row.push(unit_note.to_string());
        row.push(warnings.clone());

        let row_refs: Vec<&str> = row.iter().map(String::as_str).collect();
        write_csv_record(&mut writer, &row_refs, secrets)?;
    }

    finish_csv_writer(writer)
}

fn extract_parsed_decimals_for_items(
    items: &[BTreeMap<String, String>],
) -> Vec<BTreeMap<String, Decimal>> {
    let mut out = Vec::with_capacity(items.len());
    let mut any_decimal = false;
    for item in items {
        let mut row_map = BTreeMap::new();
        for (key, val) in item {
            if is_non_numeric_identifier_or_date_key(key) {
                continue;
            }
            if let Ok(Some(dec)) = parse_korean_decimal(val) {
                row_map.insert(key.clone(), dec);
                any_decimal = true;
            }
        }
        out.push(row_map);
    }
    if any_decimal { out } else { Vec::new() }
}

fn is_non_numeric_identifier_or_date_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "jurirno"
            | "cdpnyjurirno"
            | "parentjurirno"
            | "bizrno"
            | "unitygrupcode"
            | "jobsecode"
            | "indutycode"
            | "othbcym"
            | "presentnym"
            | "presentnyear"
            | "pdbeginpresentnym"
            | "pdendpresentnym"
            | "fondde"
            | "grinil"
            | "stacntdudt"
            | "beforebsnsstacntde"
            | "entrprsothbcde"
            | "incrprde"
            | "exclde"
            | "gracede"
            | "appnde"
            | "corp_code"
            | "stock_code"
            | "jurir_no"
            | "bizr_no"
            | "pageno"
    ) {
        return true;
    }

    lower.ends_with("jurirno")
        || lower.ends_with("bizrno")
        || lower.ends_with("code")
        || lower.ends_with("ym")
        || lower.ends_with("year")
        || lower.ends_with("de")
        || lower.ends_with("dudt")
        || lower.ends_with("date")
        || lower.ends_with("sno")
        || lower.ends_with("seq")
        || lower.ends_with("telno")
        || lower.ends_with("faxno")
}

#[derive(Debug, Serialize)]
struct JoinSummaryLine<'a> {
    record_type: &'static str,
    total_ftc_records: usize,
    matched_exact_count: usize,
    matched_renamed_count: usize,
    ambiguous_duplicate_count: usize,
    unmatched_count: usize,
    invalid_dart_jurir_count: usize,
    warnings: &'a [String],
}

#[derive(Debug, Serialize)]
struct JoinRowLine<'a> {
    record_type: &'static str,
    #[serde(flatten)]
    row: &'a crate::dart::DartJoinRow,
}

pub fn format_join_report(
    report: &DartJoinReport,
    format: OutputFormat,
    secrets: &[&SecretString],
) -> Result<String> {
    match format {
        OutputFormat::Json => serialize_json_pretty_redacted(report, "join_report", secrets),
        OutputFormat::Jsonl => {
            let mut lines = Vec::with_capacity(report.rows.len() + 1);
            let summary = JoinSummaryLine {
                record_type: "summary",
                total_ftc_records: report.total_ftc_records,
                matched_exact_count: report.matched_exact_count,
                matched_renamed_count: report.matched_renamed_count,
                ambiguous_duplicate_count: report.ambiguous_duplicate_count,
                unmatched_count: report.unmatched_count,
                invalid_dart_jurir_count: report.invalid_dart_jurir_count,
                warnings: &report.warnings,
            };
            lines.push(serialize_json_line_redacted(
                &summary,
                "join_report",
                secrets,
            )?);
            for row in &report.rows {
                let row_line = JoinRowLine {
                    record_type: "row",
                    row,
                };
                lines.push(serialize_json_line_redacted(
                    &row_line,
                    "join_report",
                    secrets,
                )?);
            }
            Ok(lines.join("\n"))
        }
        OutputFormat::Csv => {
            let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
            write_csv_record(
                &mut writer,
                &[
                    "ftc_jurirno_raw",
                    "ftc_jurirno_field",
                    "normalized_jurirno",
                    "ftc_name",
                    "unity_grup_code",
                    "unity_grup_nm",
                    "ftc_bizrno",
                    "status",
                    "matched_count",
                    "dart_corp_codes",
                    "dart_corp_names",
                    "dart_stock_codes",
                    "dart_jurir_nos",
                    "note",
                ],
                secrets,
            )?;
            for row in &report.rows {
                let status_str = match row.status {
                    JoinStatus::MatchedExact => "MatchedExact",
                    JoinStatus::MatchedRenamed => "MatchedRenamed",
                    JoinStatus::AmbiguousDuplicate => "AmbiguousDuplicate",
                    JoinStatus::Unmatched => "Unmatched",
                };
                let matched_count = row.matched_dart_records.len().to_string();
                let corp_codes = row
                    .matched_dart_records
                    .iter()
                    .map(|r| r.corp_code.as_str())
                    .collect::<Vec<_>>()
                    .join("; ");
                let corp_names = row
                    .matched_dart_records
                    .iter()
                    .map(|r| r.corp_name.as_str())
                    .collect::<Vec<_>>()
                    .join("; ");
                let stock_codes = row
                    .matched_dart_records
                    .iter()
                    .map(|r| r.stock_code.as_deref().unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join("; ");
                let jurir_nos = row
                    .matched_dart_records
                    .iter()
                    .map(|r| r.jurir_no.as_deref().unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join("; ");

                write_csv_record(
                    &mut writer,
                    &[
                        row.ftc_jurirno_raw.as_deref().unwrap_or(""),
                        row.ftc_jurirno_field.as_deref().unwrap_or(""),
                        row.normalized_jurirno.as_deref().unwrap_or(""),
                        row.ftc_name.as_deref().unwrap_or(""),
                        row.unity_grup_code.as_deref().unwrap_or(""),
                        row.unity_grup_nm.as_deref().unwrap_or(""),
                        row.ftc_bizrno.as_deref().unwrap_or(""),
                        status_str,
                        &matched_count,
                        &corp_codes,
                        &corp_names,
                        &stock_codes,
                        &jurir_nos,
                        &row.note,
                    ],
                    secrets,
                )?;
            }
            finish_csv_writer(writer)
        }
    }
}

#[derive(Debug, Serialize)]
struct LookupProvenance<'a> {
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    corp_name_filter: Option<&'a str>,
    fetched_at_utc: String,
}

#[derive(Debug, Serialize)]
struct DartCompanyBundleOutput<'a> {
    companies: [&'a DartCompanyRecord; 1],
    provenance: LookupProvenance<'a>,
}

#[derive(Debug, Serialize)]
struct DartCompanyJsonlProv<'a> {
    record_type: &'static str,
    provenance: LookupProvenance<'a>,
}

#[derive(Debug, Serialize)]
struct DartCompanyJsonlRecord<'a> {
    record_type: &'static str,
    company: &'a DartCompanyRecord,
}

pub fn format_dart_company(
    record: &DartCompanyRecord,
    format: OutputFormat,
    secrets: &[&SecretString],
) -> Result<String> {
    let fetched_at_utc = utc_now_rfc3339();
    match format {
        OutputFormat::Json => {
            let payload = DartCompanyBundleOutput {
                companies: [record],
                provenance: LookupProvenance {
                    source: "OpenDART company.json",
                    query: Some(&record.corp_code),
                    corp_name_filter: None,
                    fetched_at_utc,
                },
            };
            serialize_json_pretty_redacted(&payload, "dart_company", secrets)
        }
        OutputFormat::Jsonl => {
            let prov_line = DartCompanyJsonlProv {
                record_type: "provenance",
                provenance: LookupProvenance {
                    source: "OpenDART company.json",
                    query: Some(&record.corp_code),
                    corp_name_filter: None,
                    fetched_at_utc,
                },
            };
            let item_line = DartCompanyJsonlRecord {
                record_type: "company",
                company: record,
            };
            Ok(format!(
                "{}\n{}",
                serialize_json_line_redacted(&prov_line, "dart_company", secrets)?,
                serialize_json_line_redacted(&item_line, "dart_company", secrets)?
            ))
        }
        OutputFormat::Csv => {
            let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
            write_csv_record(
                &mut writer,
                &[
                    "corp_code",
                    "corp_name",
                    "corp_name_eng",
                    "stock_name",
                    "stock_code",
                    "ceo_nm",
                    "corp_cls",
                    "jurir_no",
                    "bizr_no",
                    "adres",
                    "hm_url",
                    "ir_url",
                    "phn_no",
                    "fax_no",
                    "induty_code",
                    "est_dt",
                    "acc_mt",
                    "_source",
                    "_fetched_at_utc",
                ],
                secrets,
            )?;
            write_csv_record(
                &mut writer,
                &[
                    &record.corp_code,
                    &record.corp_name,
                    record.corp_name_eng.as_deref().unwrap_or(""),
                    record.stock_name.as_deref().unwrap_or(""),
                    record.stock_code.as_deref().unwrap_or(""),
                    record.ceo_nm.as_deref().unwrap_or(""),
                    record.corp_cls.as_deref().unwrap_or(""),
                    record.jurir_no.as_deref().unwrap_or(""),
                    record.bizr_no.as_deref().unwrap_or(""),
                    record.adres.as_deref().unwrap_or(""),
                    record.hm_url.as_deref().unwrap_or(""),
                    record.ir_url.as_deref().unwrap_or(""),
                    record.phn_no.as_deref().unwrap_or(""),
                    record.fax_no.as_deref().unwrap_or(""),
                    record.induty_code.as_deref().unwrap_or(""),
                    record.est_dt.as_deref().unwrap_or(""),
                    record.acc_mt.as_deref().unwrap_or(""),
                    "OpenDART company.json",
                    &fetched_at_utc,
                ],
                secrets,
            )?;
            finish_csv_writer(writer)
        }
    }
}

#[derive(Debug, Serialize)]
struct CorpCodesJsonOutput<'a> {
    entries: &'a [CorpCodeEntry],
    total_count: usize,
    filtered_count: usize,
    provenance: LookupProvenance<'a>,
}

#[derive(Debug, Serialize)]
struct CorpCodesJsonlProv<'a> {
    record_type: &'static str,
    total_count: usize,
    filtered_count: usize,
    provenance: LookupProvenance<'a>,
}

#[derive(Debug, Serialize)]
struct CorpCodesJsonlEntry<'a> {
    record_type: &'static str,
    #[serde(flatten)]
    entry: &'a CorpCodeEntry,
}

pub fn format_corp_codes(
    entries: &[CorpCodeEntry],
    total_count: usize,
    query: Option<&str>,
    corp_name_filter: Option<&str>,
    format: OutputFormat,
    secrets: &[&SecretString],
) -> Result<String> {
    let fetched_at_utc = utc_now_rfc3339();
    match format {
        OutputFormat::Json => {
            let payload = CorpCodesJsonOutput {
                entries,
                total_count,
                filtered_count: entries.len(),
                provenance: LookupProvenance {
                    source: "OpenDART corpCode.xml",
                    query,
                    corp_name_filter,
                    fetched_at_utc,
                },
            };
            serialize_json_pretty_redacted(&payload, "corp_codes", secrets)
        }
        OutputFormat::Jsonl => {
            let mut lines = Vec::with_capacity(entries.len() + 1);
            let prov = CorpCodesJsonlProv {
                record_type: "provenance",
                total_count,
                filtered_count: entries.len(),
                provenance: LookupProvenance {
                    source: "OpenDART corpCode.xml",
                    query,
                    corp_name_filter,
                    fetched_at_utc,
                },
            };
            lines.push(serialize_json_line_redacted(&prov, "corp_codes", secrets)?);
            for entry in entries {
                let line = CorpCodesJsonlEntry {
                    record_type: "corp_code",
                    entry,
                };
                lines.push(serialize_json_line_redacted(&line, "corp_codes", secrets)?);
            }
            Ok(lines.join("\n"))
        }
        OutputFormat::Csv => {
            let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
            write_csv_record(
                &mut writer,
                &[
                    "corp_code",
                    "corp_name",
                    "corp_eng_name",
                    "stock_code",
                    "modify_date",
                    "_source",
                    "_fetched_at_utc",
                ],
                secrets,
            )?;
            for entry in entries {
                write_csv_record(
                    &mut writer,
                    &[
                        &entry.corp_code,
                        &entry.corp_name,
                        entry.corp_eng_name.as_deref().unwrap_or(""),
                        entry.stock_code.as_deref().unwrap_or(""),
                        entry.modify_date.as_deref().unwrap_or(""),
                        "OpenDART corpCode.xml",
                        &fetched_at_utc,
                    ],
                    secrets,
                )?;
            }
            finish_csv_writer(writer)
        }
    }
}

fn serialize_json_pretty_redacted<T: Serialize>(
    value: &T,
    field: &str,
    secrets: &[&SecretString],
) -> Result<String> {
    let mut json_val =
        serde_json::to_value(value).map_err(|err| serialization_error(field, &err.to_string()))?;
    redact_json_value(&mut json_val, secrets);
    serde_json::to_string_pretty(&json_val)
        .map_err(|err| serialization_error(field, &err.to_string()))
}

fn serialize_json_line_redacted<T: Serialize>(
    value: &T,
    field: &str,
    secrets: &[&SecretString],
) -> Result<String> {
    let mut json_val =
        serde_json::to_value(value).map_err(|err| serialization_error(field, &err.to_string()))?;
    redact_json_value(&mut json_val, secrets);
    serde_json::to_string(&json_val).map_err(|err| serialization_error(field, &err.to_string()))
}

fn write_csv_record(
    writer: &mut csv::Writer<Vec<u8>>,
    fields: &[&str],
    secrets: &[&SecretString],
) -> Result<()> {
    let sanitized: Vec<String> = fields
        .iter()
        .map(|s| {
            let redacted = redact_secrets(s, secrets);
            sanitize_csv_cell(&redacted)
        })
        .collect();
    writer
        .write_record(sanitized)
        .map_err(|err| serialization_error("csv", &err.to_string()))
}

fn finish_csv_writer(writer: csv::Writer<Vec<u8>>) -> Result<String> {
    let bytes = writer
        .into_inner()
        .map_err(|err| serialization_error("csv", &err.to_string()))?;
    String::from_utf8(bytes).map_err(|err| serialization_error("csv_utf8", &err.to_string()))
}

fn serialization_error(field: &str, reason: &str) -> EgroupError {
    EgroupError::InvalidInput {
        field: field.to_string(),
        reason: format!("failed to serialize output: {reason}"),
    }
}
