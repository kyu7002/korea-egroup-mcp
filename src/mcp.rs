use crate::budget::FetchBudget;
use crate::cli::{
    DEFAULT_MAX_BUDGET_BYTES, DEFAULT_MAX_RESPONSE_BYTES, MAX_DART_INPUT_BYTES,
    MAX_FTC_INPUT_BYTES, apply_freshness_check, build_cache_store, filter_corp_code_entries,
    parse_dart_input_rejecting_corpcode_xml, parse_ftc_records_bytes, read_bounded_file,
    resolve_operation, validate_yyyymm,
};
use crate::client::{ClientConfig, EgroupHttpClient};
use crate::dart::{DartCompanyRecord, join_ftc_with_dart};
use crate::error::{EgroupError, Result as EgroupResult};
use crate::opendart::{OpenDartClient, ZipLimits};
use crate::output::{
    OperationMetadata, OperationsOutput, OutputFormat, format_corp_codes, format_dart_company,
    format_join_report, format_paginated_result,
};
use crate::pagination::{FetchOptions, extract_public_ym_entries, fetch_all_pages};
use crate::registry::{OperationId, QueryParams, all_operations, build_query_params};
use crate::security::{
    SecretString, load_ftc_api_key, load_opendart_api_key, redact_json_value, redact_secrets,
    validate_safe_path,
};
use crate::xml::XmlParseLimits;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::QuitReason;
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

const MCP_SERVER_INSTRUCTIONS: &str = "Read-only KFTC Enterprise Group OpenAPI (15 services, 16 operations) and DART/OpenDART corporate join MCP server. API keys are read strictly from environment variables and never accepted as tool arguments.";

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ListOperationsRequest {
    /// Optional case-insensitive substring filter across operation IDs, service paths, data IDs, or notes.
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default, flatten)]
    #[schemars(skip)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct GetPublicYmRequest {
    /// Job classification code (`0001` = enterprise group disclosures, `0003` = holding company disclosures).
    #[serde(default, alias = "jobSeCode")]
    pub job_se_code: Option<String>,
    /// Optional 4-digit presentation year (`YYYY`).
    #[serde(default, alias = "presentnYear")]
    pub presentn_year: Option<String>,
    /// 1-based page number.
    #[serde(default, alias = "pageNo")]
    pub page_no: Option<u32>,
    /// Rows per page (`1..=1000`, default `100`).
    #[serde(default, alias = "numOfRows")]
    pub num_of_rows: Option<u32>,
    /// Fetch all remaining pages automatically (defaults to `true` when `page_no` is omitted, `false` otherwise).
    #[serde(default, alias = "all_pages", alias = "allPages", alias = "fetchAll")]
    pub fetch_all: Option<bool>,
    /// Optional 6-digit `YYYYMM` period to verify in the retrieved disclosure periods.
    #[serde(default, alias = "checkYm")]
    pub check_ym: Option<String>,
    /// Maximum number of pages per call (default `50`).
    #[serde(default, alias = "maxPages")]
    pub max_pages: Option<usize>,
    /// Maximum number of HTTP requests per call (default `50`).
    #[serde(default, alias = "maxRequests")]
    pub max_requests: Option<usize>,
    /// Maximum cumulative response bytes per call (default `52428800`).
    #[serde(default, alias = "maxBytes")]
    pub max_bytes: Option<usize>,
    /// Maximum single HTTP response bytes (default `10485760`).
    #[serde(default, alias = "maxResponseBytes")]
    pub max_response_bytes: Option<usize>,
    /// Maximum HTTP requests per second (default `10`; `0` disables pacing).
    #[serde(default, alias = "rateLimitPerSec")]
    pub rate_limit_per_sec: Option<u32>,
    /// Optional workspace-relative cache directory for opt-in raw/derived storage and `manifest.jsonl`.
    #[serde(default, alias = "cacheDir")]
    pub cache_dir: Option<String>,
    #[serde(default, flatten)]
    #[schemars(skip)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QueryRequest {
    /// FTC OpenAPI operation path (one of the 16 valid `OperationId` values: `publicYmListApi`, `appnGroupSttusListApi`, `appnGroupAssetsListApi`, `appnGroupAffiListApi`, `affiliationCompSttusListApi`, `financeCompSttusListApi`, `executiveCompSttusListApi`, `stockholderCompSttusListApi`, `typeOfBusinessCompSttusListApi`, `tyAssetsRentDelngDtlsListApi`, `grupRotatInvstmntListApi`, `sllInnerQotaListApi`, `innerQotaEqltrmCmprUnityListApi`, `innerQotaEqltrmCmprAssetsListApi`, `holdingGenFinCompSttusListApi`, `holdingProgCompStusListApi`) or an unambiguous service path.
    pub operation: String,
    /// `YYYY` (for `publicYmListApi`) or `YYYYMM` (for annual enterprise group operations).
    #[serde(default, alias = "presentnYear")]
    pub presentn_year: Option<String>,
    /// `YYYYMM` presentation month (for `15093661`, `15093663`, `15093666` Assets, `15091905`, `15091909`).
    #[serde(default, alias = "presentnYm")]
    pub presentn_ym: Option<String>,
    /// Start date `YYYYMMDD` (for `tyAssetsRentDelngDtlsListApi`).
    #[serde(default, alias = "pdBeginPresentnYm")]
    pub pd_begin_presentn_ym: Option<String>,
    /// End date `YYYYMMDD` (for `tyAssetsRentDelngDtlsListApi`).
    #[serde(default, alias = "pdEndPresentnYm")]
    pub pd_end_presentn_ym: Option<String>,
    /// 8-character enterprise group code (`unityGrupCode`).
    #[serde(default, alias = "unityGrupCode")]
    pub unity_grup_code: Option<String>,
    /// 13-digit corporate registration number (`jurirno`).
    #[serde(default)]
    pub jurirno: Option<String>,
    /// 10-digit business registration number (`bizrno`).
    #[serde(default)]
    pub bizrno: Option<String>,
    /// Job classification code (`0001` or `0003`, for `publicYmListApi`).
    #[serde(default, alias = "jobSeCode")]
    pub job_se_code: Option<String>,
    /// 1-based page number (default `1`).
    #[serde(default, alias = "pageNo")]
    pub page_no: Option<u32>,
    /// Rows per page (`1..=1000`, default `100`).
    #[serde(default, alias = "numOfRows")]
    pub num_of_rows: Option<u32>,
    /// Fetch all pages automatically (default `false`).
    #[serde(default, alias = "all_pages", alias = "allPages", alias = "fetchAll")]
    pub fetch_all: Option<bool>,
    /// Maximum number of pages per call (default `50`).
    #[serde(default, alias = "maxPages")]
    pub max_pages: Option<usize>,
    /// Maximum number of HTTP requests per call (default `50`).
    #[serde(default, alias = "maxRequests")]
    pub max_requests: Option<usize>,
    /// Maximum cumulative response bytes per call (default `52428800`).
    #[serde(default, alias = "maxBytes")]
    pub max_bytes: Option<usize>,
    /// Maximum single HTTP response bytes (default `10485760`).
    #[serde(default, alias = "maxResponseBytes")]
    pub max_response_bytes: Option<usize>,
    /// Maximum HTTP requests per second (default `10`; `0` disables pacing).
    #[serde(default, alias = "rateLimitPerSec")]
    pub rate_limit_per_sec: Option<u32>,
    /// Cross-check requested period against `publicYmListApi` availability (default `false`).
    #[serde(default, alias = "checkFreshness")]
    pub check_freshness: Option<bool>,
    /// Optional workspace-relative cache directory for opt-in raw/derived storage and `manifest.jsonl`.
    #[serde(default, alias = "cacheDir")]
    pub cache_dir: Option<String>,
    #[serde(default, flatten)]
    #[schemars(skip)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct JoinDartRequest {
    /// Workspace-relative path to FTC XML/JSON/JSONL file (mutually exclusive with `ftc_records`).
    #[serde(default, alias = "ftcPath", alias = "ftc_input", alias = "ftcInput")]
    pub ftc_path: Option<String>,
    /// Inline FTC item records with raw string fields (mutually exclusive with `ftc_path`).
    #[serde(default, alias = "ftcRecords")]
    pub ftc_records: Option<Vec<BTreeMap<String, String>>>,
    /// Workspace-relative path to OpenDART `company.json` file/bundle (mutually exclusive with `dart_companies`; `CORPCODE.xml` is rejected).
    #[serde(default, alias = "dartPath", alias = "dart_input", alias = "dartInput")]
    pub dart_path: Option<String>,
    /// Inline OpenDART company records (mutually exclusive with `dart_path`).
    #[serde(default, alias = "dartCompanies")]
    pub dart_companies: Option<Vec<DartCompanyRecord>>,
    /// Optional FTC operation hint when `ftc_path` points to raw XML without an unambiguous root tag.
    #[serde(default)]
    pub operation: Option<String>,
    #[serde(default, flatten)]
    #[schemars(skip)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpenDartLookupMode {
    /// Query OpenDART `company.json` by 8-digit `corp_code`.
    Company,
    /// Download and filter OpenDART `corpCode.xml` ZIP (never includes `jurir_no`).
    #[serde(alias = "corpCode", alias = "corp-code")]
    CorpCode,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LookupOpendartRequest {
    /// Lookup mode: `company` (`company.json`) or `corp_code` (`corpCode.xml` ZIP).
    pub mode: OpenDartLookupMode,
    /// 8-digit OpenDART corporate code (required when `mode = "company"`).
    #[serde(default, alias = "corpCode")]
    pub corp_code: Option<String>,
    /// Substring filter across `corp_name`, `corp_eng_name`, `corp_code`, and `stock_code` (when `mode = "corp_code"`).
    #[serde(default)]
    pub query: Option<String>,
    /// Substring filter across `corp_name` and `corp_eng_name` (when `mode = "corp_code"`).
    #[serde(default, alias = "corpName")]
    pub corp_name: Option<String>,
    /// Maximum single HTTP response bytes (default `10485760`).
    #[serde(default, alias = "maxResponseBytes")]
    pub max_response_bytes: Option<usize>,
    /// Maximum uncompressed ZIP bytes (default `67108864`).
    #[serde(default, alias = "maxZipUncompressedBytes")]
    pub max_zip_uncompressed_bytes: Option<usize>,
    /// Maximum ZIP entry count (default `10`).
    #[serde(default, alias = "maxZipEntries")]
    pub max_zip_entries: Option<usize>,
    /// Maximum compressed ZIP download bytes (default `10485760`).
    #[serde(default, alias = "maxZipCompressedBytes")]
    pub max_zip_compressed_bytes: Option<usize>,
    /// Maximum ZIP uncompressed-to-compressed ratio (default `100`).
    #[serde(default, alias = "maxZipCompressionRatio")]
    pub max_zip_compression_ratio: Option<usize>,
    #[serde(default, flatten)]
    #[schemars(skip)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone)]
pub struct EgroupMcpServer {
    workspace_root: PathBuf,
    tool_router: ToolRouter<Self>,
}

impl EgroupMcpServer {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            tool_router: Self::tool_router(),
        }
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    async fn exec_list_operations(
        &self,
        req: ListOperationsRequest,
    ) -> EgroupResult<(CallToolResult, Vec<SecretString>)> {
        let secrets = collect_runtime_secrets();
        let secret_refs: Vec<&SecretString> = secrets.iter().collect();
        validate_no_extra_params(&req.extra, &secret_refs)?;

        let needle = req
            .filter
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);

        let operations: Vec<OperationMetadata> = all_operations()
            .iter()
            .map(OperationMetadata::from)
            .filter(|op| match needle.as_ref() {
                None => true,
                Some(q) => {
                    op.id.as_str().to_lowercase().contains(q)
                        || op.data_id.to_lowercase().contains(q)
                        || op.service_path.to_lowercase().contains(q)
                        || op.operation_path.to_lowercase().contains(q)
                        || op.schedule_note.to_lowercase().contains(q)
                        || op
                            .unit_note
                            .as_deref()
                            .is_some_and(|u| u.to_lowercase().contains(q))
                        || op
                            .legacy_name_note
                            .as_deref()
                            .is_some_and(|n| n.to_lowercase().contains(q))
                }
            })
            .collect();

        let payload = OperationsOutput {
            count: operations.len(),
            operations,
        };
        let rendered =
            serde_json::to_string_pretty(&payload).map_err(|err| EgroupError::InvalidInput {
                field: "operations".to_string(),
                reason: format!("failed to serialize operations output: {err}"),
            })?;
        let res = structured_json_result(&rendered, &secret_refs)?;
        Ok((res, secrets))
    }

    async fn exec_get_public_ym(
        &self,
        req: GetPublicYmRequest,
    ) -> EgroupResult<(CallToolResult, Vec<SecretString>)> {
        let mut secrets = collect_runtime_secrets();
        {
            let pre_refs: Vec<&SecretString> = secrets.iter().collect();
            validate_no_extra_params(&req.extra, &pre_refs)?;
        }
        let spec = OperationId::PublicYmList.spec();
        let effective_page_no = req.page_no.unwrap_or(1);
        let effective_all_pages = req.fetch_all.unwrap_or(req.page_no.is_none());
        let num_of_rows = req.num_of_rows.unwrap_or(100);
        let max_pages = req.max_pages.unwrap_or(50);
        let max_requests = req.max_requests.unwrap_or(50);
        let max_bytes = req.max_bytes.unwrap_or(DEFAULT_MAX_BUDGET_BYTES);
        let max_response_bytes = req.max_response_bytes.unwrap_or(DEFAULT_MAX_RESPONSE_BYTES);
        let rate_limit_per_sec = req.rate_limit_per_sec.unwrap_or(10);

        let query = QueryParams {
            page_no: effective_page_no,
            num_of_rows,
            job_se_code: req.job_se_code,
            presentn_year: req.presentn_year,
            ..QueryParams::default()
        };

        // Pre-flight 1: validate query params and optional check_ym before touching key/cache/network
        let _ = build_query_params(spec, &query)?;
        if let Some(ref check_ym) = req.check_ym {
            validate_yyyymm("check_ym", check_ym)?;
        }

        // Pre-flight 2: validate cache_dir within workspace_root
        let cache_store = build_cache_store(
            req.cache_dir.as_deref().map(Path::new),
            &self.workspace_root,
        )?;

        // Pre-flight 3: load FTC API key and construct HTTP client
        let api_key = load_ftc_api_key()?;
        secrets.push(api_key.clone());
        let secret_refs: Vec<&SecretString> = secrets.iter().collect();

        let client = EgroupHttpClient::ftc_from_env_or_default(ClientConfig {
            max_response_bytes,
            ..ClientConfig::default()
        })?;

        let options = FetchOptions {
            budget: FetchBudget {
                max_pages,
                max_requests,
                max_bytes,
                rate_limit_per_sec: NonZeroU32::new(rate_limit_per_sec),
            },
            fetch_all_pages: effective_all_pages,
            xml_limits: XmlParseLimits {
                max_bytes: max_response_bytes,
                max_depth: 64,
            },
        };

        let mut result = fetch_all_pages(
            &client,
            spec,
            &query,
            &api_key,
            &options,
            cache_store.as_ref(),
        )
        .await?;

        if let Some(ref check_ym) = req.check_ym {
            let entries = extract_public_ym_entries(&result.items);
            let trimmed = check_ym.trim();
            let found = entries.iter().any(|entry| {
                entry.othbc_ym == trimmed
                    && query
                        .job_se_code
                        .as_deref()
                        .is_none_or(|code| entry.job_se_code == code)
            });
            if !found {
                let warning = format!(
                    "requested period '{trimmed}' is not present in retrieved publicYmListApi entries"
                );
                result.warnings.push(warning.clone());
                result.provenance.warnings.push(warning);
            }
        }

        log_warnings(&result.warnings, &secret_refs);
        let rendered = format_paginated_result(&result, OutputFormat::Json, &secret_refs)?;
        let res = structured_json_result(&rendered, &secret_refs)?;
        Ok((res, secrets))
    }

    async fn exec_query(
        &self,
        req: QueryRequest,
    ) -> EgroupResult<(CallToolResult, Vec<SecretString>)> {
        let mut secrets = collect_runtime_secrets();
        {
            let pre_refs: Vec<&SecretString> = secrets.iter().collect();
            validate_no_extra_params(&req.extra, &pre_refs)?;
        }

        // Pre-flight 1: resolve operation and validate query params
        let spec = resolve_operation(&req.operation)?;
        let query = QueryParams {
            page_no: req.page_no.unwrap_or(1),
            num_of_rows: req.num_of_rows.unwrap_or(100),
            presentn_year: req.presentn_year,
            presentn_ym: req.presentn_ym,
            unity_grup_code: req.unity_grup_code,
            jurirno: req.jurirno,
            bizrno: req.bizrno,
            job_se_code: req.job_se_code,
            pd_begin_presentn_ym: req.pd_begin_presentn_ym,
            pd_end_presentn_ym: req.pd_end_presentn_ym,
        };
        let _ = build_query_params(spec, &query)?;

        let max_pages = req.max_pages.unwrap_or(50);
        let max_requests = req.max_requests.unwrap_or(50);
        let max_bytes = req.max_bytes.unwrap_or(DEFAULT_MAX_BUDGET_BYTES);
        let max_response_bytes = req.max_response_bytes.unwrap_or(DEFAULT_MAX_RESPONSE_BYTES);
        let rate_limit_per_sec = req.rate_limit_per_sec.unwrap_or(10);
        let fetch_all = req.fetch_all.unwrap_or(false);
        let check_freshness = req.check_freshness.unwrap_or(false);

        // Pre-flight 2: validate cache_dir within workspace_root
        let cache_store = build_cache_store(
            req.cache_dir.as_deref().map(Path::new),
            &self.workspace_root,
        )?;

        // Pre-flight 3: load FTC API key and construct HTTP client
        let api_key = load_ftc_api_key()?;
        secrets.push(api_key.clone());
        let secret_refs: Vec<&SecretString> = secrets.iter().collect();

        let client = EgroupHttpClient::ftc_from_env_or_default(ClientConfig {
            max_response_bytes,
            ..ClientConfig::default()
        })?;

        let options = FetchOptions {
            budget: FetchBudget {
                max_pages,
                max_requests,
                max_bytes,
                rate_limit_per_sec: NonZeroU32::new(rate_limit_per_sec),
            },
            fetch_all_pages: fetch_all,
            xml_limits: XmlParseLimits {
                max_bytes: max_response_bytes,
                max_depth: 64,
            },
        };

        let mut result = fetch_all_pages(
            &client,
            spec,
            &query,
            &api_key,
            &options,
            cache_store.as_ref(),
        )
        .await?;

        if check_freshness && spec.id != OperationId::PublicYmList {
            apply_freshness_check(
                &client,
                spec,
                &query,
                &api_key,
                &options,
                cache_store.as_ref(),
                &mut result,
            )
            .await;
        }

        log_warnings(&result.warnings, &secret_refs);
        let rendered = format_paginated_result(&result, OutputFormat::Json, &secret_refs)?;
        let res = structured_json_result(&rendered, &secret_refs)?;
        Ok((res, secrets))
    }

    async fn exec_join_dart(
        &self,
        req: JoinDartRequest,
    ) -> EgroupResult<(CallToolResult, Vec<SecretString>)> {
        let secrets = collect_runtime_secrets();
        let secret_refs: Vec<&SecretString> = secrets.iter().collect();
        validate_no_extra_params(&req.extra, &secret_refs)?;

        let op_hint = match req.operation.as_deref() {
            Some(raw) => Some(resolve_operation(raw)?),
            None => None,
        };

        enum FtcInputSource {
            File(PathBuf),
            Inline(Vec<BTreeMap<String, String>>),
        }
        enum DartInputSource {
            File(PathBuf),
            Inline(Vec<DartCompanyRecord>),
        }

        let ftc_source = match (req.ftc_path, req.ftc_records) {
            (Some(path), None) => {
                let safe = validate_safe_path(&self.workspace_root, Path::new(&path))?;
                FtcInputSource::File(safe)
            }
            (None, Some(records)) => FtcInputSource::Inline(records),
            (Some(_), Some(_)) | (None, None) => {
                return Err(EgroupError::InvalidInput {
                    field: "ftc_path / ftc_records".to_string(),
                    reason: "provide exactly one of ftc_path or ftc_records".to_string(),
                });
            }
        };

        let dart_source = match (req.dart_path, req.dart_companies) {
            (Some(path), None) => {
                let safe = validate_safe_path(&self.workspace_root, Path::new(&path))?;
                DartInputSource::File(safe)
            }
            (None, Some(companies)) => {
                validate_inline_dart_companies(&companies)?;
                DartInputSource::Inline(companies)
            }
            (Some(_), Some(_)) | (None, None) => {
                return Err(EgroupError::InvalidInput {
                    field: "dart_path / dart_companies".to_string(),
                    reason: "provide exactly one of dart_path or dart_companies".to_string(),
                });
            }
        };

        let ftc_records = match ftc_source {
            FtcInputSource::File(safe_path) => {
                let bytes = read_bounded_file(&safe_path, MAX_FTC_INPUT_BYTES, "ftc_path")?;
                parse_ftc_records_bytes(&bytes, op_hint)?
            }
            FtcInputSource::Inline(records) => records,
        };

        let dart_companies = match dart_source {
            DartInputSource::File(safe_path) => {
                let bytes = read_bounded_file(&safe_path, MAX_DART_INPUT_BYTES, "dart_path")?;
                parse_dart_input_rejecting_corpcode_xml(&bytes)?
            }
            DartInputSource::Inline(companies) => companies,
        };

        let report = join_ftc_with_dart(&ftc_records, &dart_companies);
        log_warnings(&report.warnings, &secret_refs);
        let rendered = format_join_report(&report, OutputFormat::Json, &secret_refs)?;
        let res = structured_json_result(&rendered, &secret_refs)?;
        Ok((res, secrets))
    }

    async fn exec_lookup_opendart(
        &self,
        req: LookupOpendartRequest,
    ) -> EgroupResult<(CallToolResult, Vec<SecretString>)> {
        let mut secrets = collect_runtime_secrets();
        {
            let pre_refs: Vec<&SecretString> = secrets.iter().collect();
            validate_no_extra_params(&req.extra, &pre_refs)?;
        }
        let max_response_bytes = req.max_response_bytes.unwrap_or(DEFAULT_MAX_RESPONSE_BYTES);

        match req.mode {
            OpenDartLookupMode::Company => {
                if req.query.is_some() || req.corp_name.is_some() {
                    return Err(EgroupError::InvalidInput {
                        field: "query / corp_name".to_string(),
                        reason: "query and corp_name are only supported when mode is 'corp_code'"
                            .to_string(),
                    });
                }
                if req.max_zip_uncompressed_bytes.is_some()
                    || req.max_zip_entries.is_some()
                    || req.max_zip_compressed_bytes.is_some()
                    || req.max_zip_compression_ratio.is_some()
                {
                    return Err(EgroupError::InvalidInput {
                        field: "max_zip_*".to_string(),
                        reason: "ZIP limit parameters are only supported when mode is 'corp_code'"
                            .to_string(),
                    });
                }
                let raw_code =
                    req.corp_code
                        .as_deref()
                        .ok_or_else(|| EgroupError::InvalidInput {
                            field: "corp_code".to_string(),
                            reason: "corp_code is required when mode is 'company'".to_string(),
                        })?;
                let corp_code = raw_code.trim();
                if corp_code.len() != 8 || !corp_code.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(EgroupError::InvalidInput {
                        field: "corp_code".to_string(),
                        reason: "must be exactly 8 ASCII digits (leading zeros preserved)"
                            .to_string(),
                    });
                }

                let config = ClientConfig {
                    max_response_bytes,
                    ..ClientConfig::default()
                };
                let client = OpenDartClient::from_env_with_config(config)?;
                if let Ok(Some(key)) = load_opendart_api_key() {
                    secrets.push(key);
                }
                let secret_refs: Vec<&SecretString> = secrets.iter().collect();

                let record = client.fetch_company(corp_code).await?;
                let rendered = format_dart_company(&record, OutputFormat::Json, &secret_refs)?;
                let res = structured_json_result(&rendered, &secret_refs)?;
                Ok((res, secrets))
            }
            OpenDartLookupMode::CorpCode => {
                if req.corp_code.is_some() {
                    return Err(EgroupError::InvalidInput {
                        field: "corp_code".to_string(),
                        reason: "corp_code is only supported when mode is 'company'; use 'query' to filter by corporate code in 'corp_code' mode".to_string(),
                    });
                }
                let limits = ZipLimits {
                    max_compressed_bytes: req
                        .max_zip_compressed_bytes
                        .unwrap_or(DEFAULT_MAX_RESPONSE_BYTES),
                    max_uncompressed_bytes: req
                        .max_zip_uncompressed_bytes
                        .unwrap_or(64 * 1024 * 1024),
                    max_entries: req.max_zip_entries.unwrap_or(10),
                    max_compression_ratio: req.max_zip_compression_ratio.unwrap_or(100),
                };
                if limits.max_compressed_bytes == 0
                    || limits.max_uncompressed_bytes == 0
                    || limits.max_entries == 0
                    || limits.max_compression_ratio == 0
                {
                    return Err(EgroupError::ZipLimitExceeded {
                        reason: "ZIP limits must all be >= 1".to_string(),
                    });
                }

                let config = ClientConfig {
                    max_response_bytes: max_response_bytes.max(limits.max_compressed_bytes),
                    ..ClientConfig::default()
                };
                let client = OpenDartClient::from_env_with_config(config)?;
                if let Ok(Some(key)) = load_opendart_api_key() {
                    secrets.push(key);
                }
                let secret_refs: Vec<&SecretString> = secrets.iter().collect();

                let all_entries = client.fetch_corp_code_zip(limits).await?;
                let total_count = all_entries.len();
                let filtered = filter_corp_code_entries(
                    all_entries,
                    req.query.as_deref(),
                    req.corp_name.as_deref(),
                );
                let rendered = format_corp_codes(
                    &filtered,
                    total_count,
                    req.query.as_deref(),
                    req.corp_name.as_deref(),
                    OutputFormat::Json,
                    &secret_refs,
                )?;
                let res = structured_json_result(&rendered, &secret_refs)?;
                Ok((res, secrets))
            }
        }
    }
}

#[tool_router]
impl EgroupMcpServer {
    #[tool(
        name = "egroup_list_operations",
        description = "List all 15 KFTC Enterprise Group OpenAPI services / 16 operations with verified paths, parameter rules, unit notes, and availability caveats (no API key required).",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn egroup_list_operations(
        &self,
        Parameters(req): Parameters<ListOperationsRequest>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        Ok(map_tool_outcome(self.exec_list_operations(req).await))
    }

    #[tool(
        name = "egroup_get_public_ym",
        description = "Query KFTC publicYmListApi (15091910) to discover available disclosure year-months (othbcYm) by jobSeCode (0001/0003) and year.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn egroup_get_public_ym(
        &self,
        Parameters(req): Parameters<GetPublicYmRequest>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        Ok(map_tool_outcome(self.exec_get_public_ym(req).await))
    }

    #[tool(
        name = "egroup_query",
        description = "Query any of the 16 KFTC Enterprise Group OpenAPI operations with typed validation, lossless raw string preservation, provenance metadata, optional freshness checks, and opt-in workspace caching.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn egroup_query(
        &self,
        Parameters(req): Parameters<QueryRequest>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        Ok(map_tool_outcome(self.exec_query(req).await))
    }

    #[tool(
        name = "egroup_join_dart",
        description = "Offline normalized 13-digit jurirno <-> jurir_no join between FTC records and OpenDART company.json data. Rejects CORPCODE.xml and never auto-joins on corporate name.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn egroup_join_dart(
        &self,
        Parameters(req): Parameters<JoinDartRequest>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        Ok(map_tool_outcome(self.exec_join_dart(req).await))
    }

    #[tool(
        name = "egroup_lookup_opendart",
        description = "Opt-in read-only OpenDART lookup for company.json (by 8-digit corp_code) or corpCode.xml ZIP search (bounded ZIP extraction; requires DART_API_KEY or OPENDART_API_KEY).",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn egroup_lookup_opendart(
        &self,
        Parameters(req): Parameters<LookupOpendartRequest>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        Ok(map_tool_outcome(self.exec_lookup_opendart(req).await))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for EgroupMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "korea-egroup-mcp",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(MCP_SERVER_INSTRUCTIONS)
    }
}

/// Runs the read-only stdio MCP server over `stdin`/`stdout` (`rmcp::transport::stdio()`).
///
/// `stdout` is strictly reserved for JSON-RPC 2.0 protocol frames; all diagnostics must
/// route through `tracing` on `stderr`.
pub async fn run_mcp_stdio_server(workspace_root: PathBuf) -> EgroupResult<()> {
    let server = EgroupMcpServer::new(workspace_root);
    let running = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|err| {
            let secrets = collect_runtime_secrets();
            let refs: Vec<&SecretString> = secrets.iter().collect();
            EgroupError::Network(redact_secrets(
                &format!("MCP stdio initialization failed: {err}"),
                &refs,
            ))
        })?;

    match running.waiting().await {
        Ok(QuitReason::Closed | QuitReason::Cancelled) => Ok(()),
        Ok(other) => {
            tracing::debug!("MCP stdio server exited with reason: {other:?}");
            Ok(())
        }
        Err(err) => {
            let secrets = collect_runtime_secrets();
            let refs: Vec<&SecretString> = secrets.iter().collect();
            Err(EgroupError::Network(redact_secrets(
                &format!("MCP stdio server task failed: {err}"),
                &refs,
            )))
        }
    }
}

fn validate_inline_dart_companies(companies: &[DartCompanyRecord]) -> EgroupResult<()> {
    for company in companies {
        if let Some(status) = company.status.as_deref().map(str::trim)
            && status != "000"
        {
            return Err(EgroupError::ServiceXmlError {
                result_code: status.to_string(),
                result_msg: company
                    .message
                    .clone()
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            });
        }
        if company.corp_code.trim().is_empty() || company.corp_name.trim().is_empty() {
            return Err(EgroupError::InvalidInput {
                field: "dart_companies".to_string(),
                reason: "DART company record missing non-empty corp_code or corp_name".to_string(),
            });
        }
    }
    Ok(())
}

fn structured_json_result(
    rendered_json: &str,
    secrets: &[&SecretString],
) -> EgroupResult<CallToolResult> {
    let mut value: Value =
        serde_json::from_str(rendered_json).map_err(|err| EgroupError::InvalidInput {
            field: "mcp_response".to_string(),
            reason: format!("failed to parse serialized JSON response: {err}"),
        })?;
    redact_json_value(&mut value, secrets);
    Ok(CallToolResult::structured(value))
}

fn map_tool_outcome(outcome: EgroupResult<(CallToolResult, Vec<SecretString>)>) -> CallToolResult {
    match outcome {
        Ok((result, _secrets)) => result,
        Err(err) => {
            let secrets = collect_runtime_secrets();
            let secret_refs: Vec<&SecretString> = secrets.iter().collect();
            let redacted = redact_secrets(&err.to_string(), &secret_refs);
            tracing::warn!(
                error_kind = error_kind(&err),
                "MCP tool call failed: {redacted}"
            );
            CallToolResult::structured_error(serde_json::json!({
                "error": redacted,
                "error_kind": error_kind(&err),
            }))
        }
    }
}

fn error_kind(err: &EgroupError) -> &'static str {
    match err {
        EgroupError::MissingApiKey { .. } => "missing_api_key",
        EgroupError::InvalidInput { .. } => "invalid_input",
        EgroupError::DisallowedHost { .. } => "disallowed_host",
        EgroupError::RedirectBlocked => "redirect_blocked",
        EgroupError::InsecureScheme => "insecure_scheme",
        EgroupError::HttpAuthDenied { .. } => "http_auth_denied",
        EgroupError::GatewayXmlError { .. } => "gateway_xml_error",
        EgroupError::ServiceXmlError { .. } => "service_xml_error",
        EgroupError::XmlParse(_) => "xml_parse",
        EgroupError::ResponseTooLarge { .. } => "response_too_large",
        EgroupError::PaginationAnomaly { .. } => "pagination_anomaly",
        EgroupError::BudgetExceeded { .. } => "budget_exceeded",
        EgroupError::PathViolation { .. } => "path_violation",
        EgroupError::ZipLimitExceeded { .. } => "zip_limit_exceeded",
        EgroupError::Network(_) => "network",
    }
}

fn log_warnings(warnings: &[String], secrets: &[&SecretString]) {
    for warning in warnings {
        let safe = redact_secrets(warning, secrets);
        tracing::warn!("{safe}");
    }
}

fn validate_no_extra_params(
    extra: &BTreeMap<String, Value>,
    secrets: &[&SecretString],
) -> EgroupResult<()> {
    if extra.is_empty() {
        return Ok(());
    }
    for key in extra.keys() {
        let safe_key = redact_secrets(key, secrets);
        if is_forbidden_credential_key(key) {
            return Err(EgroupError::InvalidInput {
                field: safe_key,
                reason: "API keys and credentials must never be passed as MCP tool arguments; set environment variables instead".to_string(),
            });
        }
    }
    let first_key = extra
        .keys()
        .next()
        .map(|k| redact_secrets(k, secrets))
        .unwrap_or_default();
    Err(EgroupError::InvalidInput {
        field: first_key.clone(),
        reason: format!("unknown or unsupported tool parameter '{first_key}'"),
    })
}

fn is_forbidden_credential_key(key: &str) -> bool {
    let norm: String = key
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    matches!(
        norm.as_str(),
        "servicekey"
            | "crtfckey"
            | "apikey"
            | "key"
            | "token"
            | "accesstoken"
            | "secret"
            | "authorization"
            | "egroupapikey"
            | "datagokrservicekey"
            | "kftcegroupservicekey"
            | "dartapikey"
            | "opendartapikey"
    )
}

fn collect_runtime_secrets() -> Vec<SecretString> {
    let mut secrets = Vec::new();
    if let Ok(key) = load_ftc_api_key() {
        secrets.push(key);
    }
    if let Ok(Some(key)) = load_opendart_api_key() {
        secrets.push(key);
    }
    secrets
}
