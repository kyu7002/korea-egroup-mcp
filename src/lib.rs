#![forbid(unsafe_code)]

pub mod budget;
pub mod cache;
pub mod cli;
pub mod client;
pub mod dart;
pub mod error;
pub mod mcp;
pub mod opendart;
pub mod output;
pub mod pagination;
pub mod provenance;
pub mod registry;
pub mod security;
pub mod xml;

pub use budget::{BudgetTracker, BudgetUsage, FetchBudget};
pub use cache::{
    CACHE_DIR_ENV_VAR, CacheConfig, CacheKey, CacheStore, CachedPage, ManifestEntry,
    resolve_cache_dir, resolve_cache_dir_with,
};
pub use cli::{
    Cli, CliOutcome, Commands, JoinDartArgs, LookupDartArgs, LookupDartCommands,
    LookupDartCompanyArgs, LookupDartCorpCodeArgs, OperationArg, OperationsArgs, PublicYmArgs,
    QueryArgs, parse_ftc_records_bytes, resolve_operation, run as run_cli,
};
pub use client::{
    ClientConfig, EgroupHttpClient, HttpResponsePayload, OPENDART_API_BASE_URL,
    TEST_FTC_BASE_URL_ENV, TEST_OPENDART_BASE_URL_ENV, TlsBackendKind, is_pre_percent_encoded,
};
pub use dart::{
    CorpCodeEntry, DartCompanyRecord, DartJoinReport, DartJoinRow, JoinStatus, join_ftc_with_dart,
    load_dart_companies_from_path, normalize_bizr_no, normalize_corp_name, normalize_jurir_no,
    parse_corp_code_xml, parse_corp_code_xml_with_limits, parse_corp_code_xml_with_secrets,
    parse_dart_companies_json,
};
pub use error::{EgroupError, Result};
pub use mcp::{
    EgroupMcpServer, GetPublicYmRequest, JoinDartRequest, ListOperationsRequest,
    LookupOpendartRequest, OpenDartLookupMode, QueryRequest, run_mcp_stdio_server,
};
pub use opendart::{OpenDartClient, ZipLimits, parse_corp_code_zip_bytes};
pub use output::{
    OperationMetadata, OperationsOutput, OutputFormat, ParamRuleMetadata, format_corp_codes,
    format_dart_company, format_join_report, format_operations, format_paginated_result,
    sanitize_csv_cell,
};
pub use pagination::{
    FetchOptions, FreshnessCheck, PaginatedResult, PublicYmEntry, check_ym_freshness,
    extract_public_ym_entries, fetch_all_pages, fetch_public_ym,
};
pub use provenance::{
    PageProvenance, Provenance, extract_requested_period, sanitize_query_params, sha256_hex,
    utc_now_rfc3339,
};
pub use registry::{
    FTC_API_BASE_URL, OperationId, OperationSpec, ParamKind, ParamRule, QueryParams,
    all_operations, build_endpoint_url, build_query_params, find_operation_by_path,
};
pub use security::{
    FTC_ALLOWED_HOSTS, FTC_API_KEY_ENV_VARS, OPENDART_ALLOWED_HOSTS, OPENDART_API_KEY_ENV_VARS,
    SecretString, load_ftc_api_key, load_ftc_api_key_with, load_opendart_api_key,
    load_opendart_api_key_with, redact_json_value, redact_secrets, validate_endpoint_url,
    validate_safe_path,
};
pub use xml::{
    ApiPage, PageHeader, XmlEnvelopeKind, XmlParseLimits, decode_xml_bytes_strict,
    looks_like_xml_bytes, parse_ftc_response, parse_ftc_response_with_secrets,
    parse_korean_decimal,
};
