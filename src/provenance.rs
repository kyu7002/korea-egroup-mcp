use crate::registry::{OperationId, OperationSpec, QueryParams};
use crate::security::{SecretString, redact_secrets};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageProvenance {
    pub page_no: u32,
    pub http_status: u16,
    pub redacted_url: String,
    pub sha256: String,
    pub byte_len: usize,
    pub from_cache: bool,
    pub fetched_at_utc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub operation: OperationId,
    pub data_id: String,
    pub service_path: String,
    pub operation_path: String,
    pub redacted_endpoint_url: String,
    pub redacted_urls: Vec<String>,
    pub query_params: BTreeMap<String, String>,
    pub requested_period: Option<String>,
    pub fetched_at_utc: String,
    pub pages_fetched: usize,
    pub reported_total_count: Option<u64>,
    pub raw_sha256s: Vec<String>,
    pub page_traces: Vec<PageProvenance>,
    pub unit_note: Option<String>,
    pub schedule_note: String,
    pub legacy_name_note: Option<String>,
    pub availability_cutoff: Option<String>,
    pub warnings: Vec<String>,
    pub cache_hit: bool,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn utc_now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn sanitize_query_params(
    params: &[(&str, String)],
    secrets: &[&SecretString],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in params {
        if k.eq_ignore_ascii_case("serviceKey") || k.eq_ignore_ascii_case("crtfc_key") {
            continue;
        }
        out.insert((*k).to_string(), redact_secrets(v, secrets));
    }
    out
}

pub fn extract_requested_period(query: &QueryParams) -> Option<String> {
    if let Some(year) = query.presentn_year.as_deref() {
        return Some(year.trim().to_string());
    }
    if let Some(ym) = query.presentn_ym.as_deref() {
        return Some(ym.trim().to_string());
    }
    match (
        query.pd_begin_presentn_ym.as_deref(),
        query.pd_end_presentn_ym.as_deref(),
    ) {
        (Some(begin), Some(end)) => Some(format!("{}..{}", begin.trim(), end.trim())),
        (Some(begin), None) => Some(format!("{}..", begin.trim())),
        (None, Some(end)) => Some(format!("..{}", end.trim())),
        (None, None) => None,
    }
}

impl Provenance {
    pub fn build(
        spec: &OperationSpec,
        query: &QueryParams,
        sanitized_params: BTreeMap<String, String>,
        reported_total_count: Option<u64>,
        mut page_traces: Vec<PageProvenance>,
        warnings: Vec<String>,
        secrets: &[&SecretString],
    ) -> Self {
        let mut redacted_urls = Vec::with_capacity(page_traces.len());
        let mut raw_sha256s = Vec::with_capacity(page_traces.len());
        for trace in &mut page_traces {
            trace.redacted_url = redact_secrets(&trace.redacted_url, secrets);
            redacted_urls.push(trace.redacted_url.clone());
            raw_sha256s.push(trace.sha256.clone());
        }

        let redacted_endpoint_url = redacted_urls.first().cloned().unwrap_or_default();
        let cache_hit = !page_traces.is_empty() && page_traces.iter().all(|t| t.from_cache);
        let fetched_at_utc = page_traces
            .last()
            .map(|t| t.fetched_at_utc.clone())
            .unwrap_or_else(utc_now_rfc3339);

        let sanitized_warnings = warnings
            .into_iter()
            .map(|w| redact_secrets(&w, secrets))
            .collect();

        Self {
            operation: spec.id,
            data_id: spec.data_id.to_string(),
            service_path: spec.service_path.to_string(),
            operation_path: spec.operation_path.to_string(),
            redacted_endpoint_url,
            redacted_urls,
            query_params: sanitized_params,
            requested_period: extract_requested_period(query),
            fetched_at_utc,
            pages_fetched: page_traces.len(),
            reported_total_count,
            raw_sha256s,
            page_traces,
            unit_note: spec.unit_note.map(ToString::to_string),
            schedule_note: spec.schedule_note.to_string(),
            legacy_name_note: spec.legacy_name_note.map(ToString::to_string),
            availability_cutoff: spec.availability_cutoff.map(ToString::to_string),
            warnings: sanitized_warnings,
            cache_hit,
        }
    }
}
