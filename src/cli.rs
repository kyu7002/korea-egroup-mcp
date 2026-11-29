use crate::budget::FetchBudget;
use crate::cache::{CacheConfig, CacheStore, resolve_cache_dir};
use crate::client::{ClientConfig, EgroupHttpClient, HttpResponsePayload};
use crate::dart::{
    CorpCodeEntry, DartCompanyRecord, join_ftc_with_dart, parse_dart_companies_json,
};
use crate::error::{EgroupError, Result};
use crate::opendart::{OpenDartClient, ZipLimits};
use crate::output::{
    OutputFormat, format_corp_codes, format_dart_company, format_join_report, format_operations,
    format_paginated_result, sanitize_csv_cell,
};
use crate::pagination::{
    FetchOptions, PaginatedResult, check_ym_freshness, extract_public_ym_entries, fetch_all_pages,
    fetch_public_ym,
};
use crate::registry::{
    OperationId, OperationSpec, QueryParams, all_operations, build_query_params,
};
use crate::security::{
    SecretString, load_ftc_api_key, load_opendart_api_key, redact_json_value, redact_secrets,
    validate_safe_path,
};
use crate::xml::{
    XmlParseLimits, decode_xml_bytes_strict, looks_like_xml_bytes, parse_ftc_response,
};
use clap::{Args, Parser, Subcommand};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub(crate) const DEFAULT_MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const DEFAULT_MAX_BUDGET_BYTES: usize = 50 * 1024 * 1024;
pub(crate) const MAX_FTC_INPUT_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_DART_INPUT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Parser)]
#[command(
    name = "korea-egroup-mcp",
    version,
    about = "Independent CLI & read-only stdio MCP server for KFTC Enterprise Group OpenAPI and DART joins"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// List all 16 supported KFTC Enterprise Group OpenAPI operations (no API key required)
    Operations(OperationsArgs),
    /// Query available disclosure year-months (publicYmListApi / 15091910)
    PublicYm(PublicYmArgs),
    /// Query any of the 16 KFTC Enterprise Group OpenAPI operations
    Query(QueryArgs),
    /// Join FTC records with OpenDART company.json records on normalized 13-digit jurirno
    JoinDart(JoinDartArgs),
    /// Opt-in OpenDART lookups (company.json / corpCode.xml)
    LookupDart(LookupDartArgs),
    /// Start the read-only stdio MCP server
    Mcp,
}

#[derive(Debug, Args)]
pub struct OperationsArgs {
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,
    /// Prepend a UTF-8 BOM (EF BB BF) to CSV output for spreadsheet/Excel compatibility (valid only with --format csv)
    #[arg(long, default_value_t = false)]
    pub csv_bom: bool,
    #[arg(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PublicYmArgs {
    #[arg(long, value_name = "CODE")]
    pub job_se_code: Option<String>,
    #[arg(long, value_name = "YYYY")]
    pub presentn_year: Option<String>,
    #[arg(long, value_name = "N")]
    pub page_no: Option<u32>,
    #[arg(long, default_value_t = 100, value_name = "N")]
    pub num_of_rows: u32,
    #[arg(
        long,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true",
        value_name = "BOOL"
    )]
    pub all_pages: Option<bool>,
    #[arg(long, default_value_t = 50, value_name = "N")]
    pub max_pages: usize,
    #[arg(long, default_value_t = 50, value_name = "N")]
    pub max_requests: usize,
    #[arg(long, default_value_t = DEFAULT_MAX_BUDGET_BYTES, value_name = "BYTES")]
    pub max_bytes: usize,
    #[arg(long, default_value_t = DEFAULT_MAX_RESPONSE_BYTES, value_name = "BYTES")]
    pub max_response_bytes: usize,
    #[arg(long, default_value_t = 10, value_name = "N")]
    pub rate_limit_per_sec: u32,
    #[arg(long, value_name = "PATH")]
    pub cache_dir: Option<PathBuf>,
    #[arg(long, value_name = "YYYYMM")]
    pub check_ym: Option<String>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,
    /// Prepend a UTF-8 BOM (EF BB BF) to CSV output for spreadsheet/Excel compatibility (valid only with --format csv)
    #[arg(long, default_value_t = false)]
    pub csv_bom: bool,
    #[arg(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct OperationArg {
    #[arg(value_name = "OPERATION")]
    pub operation_pos: Option<String>,
    #[arg(long = "operation", value_name = "OPERATION")]
    pub operation_flag: Option<String>,
}

impl OperationArg {
    pub fn as_str(&self) -> &str {
        self.operation_pos
            .as_deref()
            .or(self.operation_flag.as_deref())
            .unwrap_or("")
    }
}

#[derive(Debug, Args)]
pub struct QueryArgs {
    #[command(flatten)]
    pub operation_arg: OperationArg,
    #[arg(long, value_name = "YYYY|YYYYMM")]
    pub presentn_year: Option<String>,
    #[arg(long, value_name = "YYYYMM")]
    pub presentn_ym: Option<String>,
    #[arg(long, value_name = "YYYYMMDD")]
    pub pd_begin_presentn_ym: Option<String>,
    #[arg(long, value_name = "YYYYMMDD")]
    pub pd_end_presentn_ym: Option<String>,
    #[arg(long, value_name = "CODE")]
    pub unity_grup_code: Option<String>,
    #[arg(long, value_name = "JURIRNO")]
    pub jurirno: Option<String>,
    #[arg(long, value_name = "BIZRNO")]
    pub bizrno: Option<String>,
    #[arg(long, value_name = "CODE")]
    pub job_se_code: Option<String>,
    #[arg(long, default_value_t = 1, value_name = "N")]
    pub page_no: u32,
    #[arg(long, default_value_t = 100, value_name = "N")]
    pub num_of_rows: u32,
    #[arg(
        long,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true",
        default_value_t = false,
        value_name = "BOOL"
    )]
    pub all_pages: bool,
    #[arg(long, default_value_t = 50, value_name = "N")]
    pub max_pages: usize,
    #[arg(long, default_value_t = 50, value_name = "N")]
    pub max_requests: usize,
    #[arg(long, default_value_t = DEFAULT_MAX_BUDGET_BYTES, value_name = "BYTES")]
    pub max_bytes: usize,
    #[arg(long, default_value_t = DEFAULT_MAX_RESPONSE_BYTES, value_name = "BYTES")]
    pub max_response_bytes: usize,
    #[arg(long, default_value_t = 10, value_name = "N")]
    pub rate_limit_per_sec: u32,
    #[arg(long, default_value_t = false)]
    pub check_freshness: bool,
    #[arg(long, value_name = "PATH")]
    pub cache_dir: Option<PathBuf>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,
    /// Prepend a UTF-8 BOM (EF BB BF) to CSV output for spreadsheet/Excel compatibility (valid only with --format csv)
    #[arg(long, default_value_t = false)]
    pub csv_bom: bool,
    #[arg(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct JoinDartArgs {
    #[arg(long, value_name = "PATH")]
    pub ftc_input: PathBuf,
    #[arg(long, value_name = "PATH")]
    pub dart_input: PathBuf,
    #[arg(long, value_name = "OPERATION")]
    pub operation: Option<String>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,
    /// Prepend a UTF-8 BOM (EF BB BF) to CSV output for spreadsheet/Excel compatibility (valid only with --format csv)
    #[arg(long, default_value_t = false)]
    pub csv_bom: bool,
    #[arg(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct LookupDartArgs {
    #[command(subcommand)]
    pub command: LookupDartCommands,
}

#[derive(Debug, Subcommand)]
pub enum LookupDartCommands {
    /// Query OpenDART company.json by 8-digit corp_code
    Company(LookupDartCompanyArgs),
    /// Download and search OpenDART corpCode.xml ZIP
    CorpCode(LookupDartCorpCodeArgs),
}

#[derive(Debug, Args)]
pub struct LookupDartCompanyArgs {
    #[arg(long, value_name = "CORP_CODE")]
    pub corp_code: String,
    #[arg(long, default_value_t = DEFAULT_MAX_RESPONSE_BYTES, value_name = "BYTES")]
    pub max_response_bytes: usize,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,
    /// Prepend a UTF-8 BOM (EF BB BF) to CSV output for spreadsheet/Excel compatibility (valid only with --format csv)
    #[arg(long, default_value_t = false)]
    pub csv_bom: bool,
    #[arg(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct LookupDartCorpCodeArgs {
    #[arg(long, value_name = "TEXT")]
    pub query: Option<String>,
    #[arg(long, value_name = "TEXT")]
    pub corp_name: Option<String>,
    #[arg(long, default_value_t = 64 * 1024 * 1024, value_name = "BYTES")]
    pub max_zip_uncompressed_bytes: usize,
    #[arg(long, default_value_t = 10, value_name = "N")]
    pub max_zip_entries: usize,
    #[arg(long, default_value_t = DEFAULT_MAX_RESPONSE_BYTES, value_name = "BYTES")]
    pub max_zip_compressed_bytes: usize,
    #[arg(long, default_value_t = 100, value_name = "RATIO")]
    pub max_zip_compression_ratio: usize,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,
    /// Prepend a UTF-8 BOM (EF BB BF) to CSV output for spreadsheet/Excel compatibility (valid only with --format csv)
    #[arg(long, default_value_t = false)]
    pub csv_bom: bool,
    #[arg(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

pub enum CliOutcome {
    Success,
}

pub async fn run(cli: Cli) -> Result<CliOutcome> {
    let workspace_root = std::env::current_dir().map_err(|err| EgroupError::InvalidInput {
        field: "workspace_root".to_string(),
        reason: format!("failed to resolve current working directory: {err}"),
    })?;

    match cli.command {
        Commands::Operations(args) => {
            validate_csv_bom_flag(args.format, args.csv_bom)?;
            let safe_output = validate_optional_output(&workspace_root, args.output.as_deref())?;
            let rendered = format_operations(args.format, &[])?;
            emit_output(
                &rendered,
                args.format,
                args.csv_bom,
                safe_output.as_deref(),
                &[],
            )?;
            Ok(CliOutcome::Success)
        }
        Commands::PublicYm(args) => {
            run_public_ym(args, &workspace_root).await?;
            Ok(CliOutcome::Success)
        }
        Commands::Query(args) => {
            run_query(args, &workspace_root).await?;
            Ok(CliOutcome::Success)
        }
        Commands::JoinDart(args) => {
            run_join_dart(args, &workspace_root)?;
            Ok(CliOutcome::Success)
        }
        Commands::LookupDart(args) => {
            run_lookup_dart(args, &workspace_root).await?;
            Ok(CliOutcome::Success)
        }
        Commands::Mcp => {
            crate::mcp::run_mcp_stdio_server(workspace_root).await?;
            Ok(CliOutcome::Success)
        }
    }
}

pub fn resolve_operation(raw: &str) -> Result<&'static OperationSpec> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EgroupError::InvalidInput {
            field: "operation".to_string(),
            reason: "operation name must not be empty".to_string(),
        });
    }

    if let Ok(op_id) = OperationId::from_str(trimmed) {
        return Ok(op_id.spec());
    }

    let service_matches: Vec<&'static OperationSpec> = all_operations()
        .iter()
        .filter(|op| op.service_path == trimmed)
        .collect();

    match service_matches.len() {
        1 => Ok(service_matches[0]),
        len if len > 1 => {
            let options: Vec<&'static str> =
                service_matches.iter().map(|s| s.operation_path).collect();
            Err(EgroupError::InvalidInput {
                field: "operation".to_string(),
                reason: format!(
                    "ambiguous service_path '{trimmed}'; specify exact operation_path: {}",
                    options.join(" or ")
                ),
            })
        }
        _ => Err(EgroupError::InvalidInput {
            field: "operation".to_string(),
            reason: format!("unknown operation '{trimmed}'"),
        }),
    }
}

async fn run_public_ym(args: PublicYmArgs, workspace_root: &Path) -> Result<()> {
    let spec = OperationId::PublicYmList.spec();
    let effective_page_no = args.page_no.unwrap_or(1);
    let effective_all_pages = args.all_pages.unwrap_or(args.page_no.is_none());

    let query = QueryParams {
        page_no: effective_page_no,
        num_of_rows: args.num_of_rows,
        job_se_code: args.job_se_code,
        presentn_year: args.presentn_year,
        ..QueryParams::default()
    };

    // Pre-flight 1: validate query params and optional --check-ym before touching key/cache/network
    validate_csv_bom_flag(args.format, args.csv_bom)?;
    let _ = build_query_params(spec, &query)?;
    if let Some(ref check_ym) = args.check_ym {
        validate_yyyymm("check_ym", check_ym)?;
    }

    // Pre-flight 2: validate cache_dir and output paths within workspace_root
    let cache_store = build_cache_store(args.cache_dir.as_deref(), workspace_root)?;
    let safe_output = validate_optional_output(workspace_root, args.output.as_deref())?;

    // Pre-flight 3: load API key and build HTTP client
    let api_key = load_ftc_api_key()?;
    let secrets = [&api_key];

    let client_config = ClientConfig {
        max_response_bytes: args.max_response_bytes,
        ..ClientConfig::default()
    };
    let client = EgroupHttpClient::ftc_from_env_or_default(client_config)?;

    let options = FetchOptions {
        budget: FetchBudget {
            max_pages: args.max_pages,
            max_requests: args.max_requests,
            max_bytes: args.max_bytes,
            rate_limit_per_sec: NonZeroU32::new(args.rate_limit_per_sec),
        },
        fetch_all_pages: effective_all_pages,
        xml_limits: XmlParseLimits {
            max_bytes: args.max_response_bytes,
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

    if let Some(ref check_ym) = args.check_ym {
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

    emit_warnings(&result.warnings, &secrets);
    let rendered = format_paginated_result(&result, args.format, &secrets)?;
    emit_output(
        &rendered,
        args.format,
        args.csv_bom,
        safe_output.as_deref(),
        &secrets,
    )
}

async fn run_query(args: QueryArgs, workspace_root: &Path) -> Result<()> {
    // Pre-flight 1: resolve operation and validate query params
    validate_csv_bom_flag(args.format, args.csv_bom)?;
    let spec = resolve_operation(args.operation_arg.as_str())?;
    let query = QueryParams {
        page_no: args.page_no,
        num_of_rows: args.num_of_rows,
        presentn_year: args.presentn_year,
        presentn_ym: args.presentn_ym,
        unity_grup_code: args.unity_grup_code,
        jurirno: args.jurirno,
        bizrno: args.bizrno,
        job_se_code: args.job_se_code,
        pd_begin_presentn_ym: args.pd_begin_presentn_ym,
        pd_end_presentn_ym: args.pd_end_presentn_ym,
    };
    let _ = build_query_params(spec, &query)?;

    // Pre-flight 2: validate cache_dir and output paths within workspace_root
    let cache_store = build_cache_store(args.cache_dir.as_deref(), workspace_root)?;
    let safe_output = validate_optional_output(workspace_root, args.output.as_deref())?;

    // Pre-flight 3: load API key and build HTTP client
    let api_key = load_ftc_api_key()?;
    let secrets = [&api_key];

    let client_config = ClientConfig {
        max_response_bytes: args.max_response_bytes,
        ..ClientConfig::default()
    };
    let client = EgroupHttpClient::ftc_from_env_or_default(client_config)?;

    let options = FetchOptions {
        budget: FetchBudget {
            max_pages: args.max_pages,
            max_requests: args.max_requests,
            max_bytes: args.max_bytes,
            rate_limit_per_sec: NonZeroU32::new(args.rate_limit_per_sec),
        },
        fetch_all_pages: args.all_pages,
        xml_limits: XmlParseLimits {
            max_bytes: args.max_response_bytes,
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

    if args.check_freshness && spec.id != OperationId::PublicYmList {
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

    emit_warnings(&result.warnings, &secrets);
    let rendered = format_paginated_result(&result, args.format, &secrets)?;
    emit_output(
        &rendered,
        args.format,
        args.csv_bom,
        safe_output.as_deref(),
        &secrets,
    )
}

pub(crate) async fn apply_freshness_check(
    client: &EgroupHttpClient,
    spec: &OperationSpec,
    query: &QueryParams,
    api_key: &SecretString,
    caller_options: &FetchOptions,
    cache_store: Option<&CacheStore>,
    result: &mut PaginatedResult,
) {
    if spec.id == OperationId::PublicYmList {
        return;
    }
    let Some(ym) = query
        .presentn_year
        .as_deref()
        .or(query.presentn_ym.as_deref())
        .map(str::trim)
        .filter(|s| s.len() == 6)
    else {
        return;
    };

    let used_requests = result
        .provenance
        .page_traces
        .iter()
        .filter(|t| !t.from_cache)
        .count();
    let used_pages = result.pages_fetched;
    let used_bytes: usize = result
        .provenance
        .page_traces
        .iter()
        .filter(|t| !t.from_cache)
        .map(|t| t.byte_len)
        .sum();

    let remaining_requests = caller_options
        .budget
        .max_requests
        .saturating_sub(used_requests);
    let remaining_pages = caller_options.budget.max_pages.saturating_sub(used_pages);
    let remaining_bytes = caller_options.budget.max_bytes.saturating_sub(used_bytes);

    if remaining_requests == 0 || remaining_pages == 0 || remaining_bytes == 0 {
        let warn = format!(
            "freshness check skipped: remaining caller budget exhausted (remaining_requests={remaining_requests}, remaining_pages={remaining_pages}, remaining_bytes={remaining_bytes})"
        );
        push_unique_warning(result, warn);
        return;
    }

    let job_code = match spec.id {
        OperationId::HoldingGenFinCompSttusList | OperationId::HoldingProgCompStusList => {
            Some("0003")
        }
        _ => Some("0001"),
    };
    let ym_options = FetchOptions {
        budget: FetchBudget {
            max_pages: remaining_pages.min(10),
            max_requests: remaining_requests.min(10),
            max_bytes: remaining_bytes,
            rate_limit_per_sec: caller_options.budget.rate_limit_per_sec,
        },
        fetch_all_pages: true,
        xml_limits: caller_options.xml_limits,
    };

    match fetch_public_ym(client, api_key, job_code, None, &ym_options, cache_store).await {
        Ok((_ym_res, entries)) => {
            let freshness = check_ym_freshness(spec, ym, &entries);
            if let Some(warn) = freshness.warning {
                push_unique_warning(result, warn);
            }
        }
        Err(err) => {
            let safe_err = redact_secrets(&err.to_string(), &[api_key]);
            let warn = format!(
                "freshness check via publicYmListApi failed after primary query succeeded: {safe_err}"
            );
            push_unique_warning(result, warn);
        }
    }
}

fn push_unique_warning(result: &mut PaginatedResult, warn: String) {
    if !result
        .warnings
        .iter()
        .any(|existing| existing == &warn || existing.starts_with(&warn))
    {
        result.warnings.push(warn.clone());
        result.provenance.warnings.push(warn);
    }
}

fn run_join_dart(args: JoinDartArgs, workspace_root: &Path) -> Result<()> {
    // Pre-flight 1: optional operation hint and output format validation
    validate_csv_bom_flag(args.format, args.csv_bom)?;
    let op_hint = match args.operation.as_deref() {
        Some(raw) => Some(resolve_operation(raw)?),
        None => None,
    };

    // Pre-flight 2: validate all paths within workspace_root before any reads/writes
    let safe_ftc_path = validate_safe_path(workspace_root, &args.ftc_input)?;
    let safe_dart_path = validate_safe_path(workspace_root, &args.dart_input)?;
    let safe_output = validate_optional_output(workspace_root, args.output.as_deref())?;

    let ftc_bytes = read_bounded_file(&safe_ftc_path, MAX_FTC_INPUT_BYTES, "ftc_input")?;
    let ftc_records = parse_ftc_records_bytes(&ftc_bytes, op_hint)?;

    let dart_bytes = read_bounded_file(&safe_dart_path, MAX_DART_INPUT_BYTES, "dart_input")?;
    let dart_companies = parse_dart_input_rejecting_corpcode_xml(&dart_bytes)?;

    let report = join_ftc_with_dart(&ftc_records, &dart_companies);
    emit_warnings(&report.warnings, &[]);
    let rendered = format_join_report(&report, args.format, &[])?;
    emit_output(
        &rendered,
        args.format,
        args.csv_bom,
        safe_output.as_deref(),
        &[],
    )
}

async fn run_lookup_dart(args: LookupDartArgs, workspace_root: &Path) -> Result<()> {
    match args.command {
        LookupDartCommands::Company(c_args) => {
            // Pre-flight 1: validate corp_code and output path before loading key/client
            validate_csv_bom_flag(c_args.format, c_args.csv_bom)?;
            let corp_code = c_args.corp_code.trim();
            if corp_code.len() != 8 || !corp_code.bytes().all(|b| b.is_ascii_digit()) {
                return Err(EgroupError::InvalidInput {
                    field: "corp_code".to_string(),
                    reason: "must be exactly 8 ASCII digits (leading zeros preserved)".to_string(),
                });
            }
            let safe_output = validate_optional_output(workspace_root, c_args.output.as_deref())?;

            let config = ClientConfig {
                max_response_bytes: c_args.max_response_bytes,
                ..ClientConfig::default()
            };
            let client = OpenDartClient::from_env_with_config(config)?;
            let secrets_owned = load_opendart_api_key()?;
            let secret_refs: Vec<&SecretString> = secrets_owned.iter().collect();

            let record: DartCompanyRecord = client.fetch_company(corp_code).await?;
            let rendered = format_dart_company(&record, c_args.format, &secret_refs)?;
            emit_output(
                &rendered,
                c_args.format,
                c_args.csv_bom,
                safe_output.as_deref(),
                &secret_refs,
            )
        }
        LookupDartCommands::CorpCode(z_args) => {
            // Pre-flight 1: validate ZipLimits and output path before loading key/client
            validate_csv_bom_flag(z_args.format, z_args.csv_bom)?;
            let limits = ZipLimits {
                max_compressed_bytes: z_args.max_zip_compressed_bytes,
                max_uncompressed_bytes: z_args.max_zip_uncompressed_bytes,
                max_entries: z_args.max_zip_entries,
                max_compression_ratio: z_args.max_zip_compression_ratio,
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
            let safe_output = validate_optional_output(workspace_root, z_args.output.as_deref())?;

            let config = ClientConfig {
                max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES.max(limits.max_compressed_bytes),
                ..ClientConfig::default()
            };
            let client = OpenDartClient::from_env_with_config(config)?;
            let secrets_owned = load_opendart_api_key()?;
            let secret_refs: Vec<&SecretString> = secrets_owned.iter().collect();

            let all_entries = client.fetch_corp_code_zip(limits).await?;
            let total_count = all_entries.len();
            let filtered = filter_corp_code_entries(
                all_entries,
                z_args.query.as_deref(),
                z_args.corp_name.as_deref(),
            );
            let rendered = format_corp_codes(
                &filtered,
                total_count,
                z_args.query.as_deref(),
                z_args.corp_name.as_deref(),
                z_args.format,
                &secret_refs,
            )?;
            emit_output(
                &rendered,
                z_args.format,
                z_args.csv_bom,
                safe_output.as_deref(),
                &secret_refs,
            )
        }
    }
}

pub(crate) fn filter_corp_code_entries(
    entries: Vec<CorpCodeEntry>,
    query: Option<&str>,
    corp_name: Option<&str>,
) -> Vec<CorpCodeEntry> {
    let q_norm = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let name_norm = corp_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    if q_norm.is_none() && name_norm.is_none() {
        return entries;
    }

    entries
        .into_iter()
        .filter(|entry| {
            let name_ok = name_norm.as_ref().is_none_or(|needle| {
                entry.corp_name.to_lowercase().contains(needle)
                    || entry
                        .corp_eng_name
                        .as_deref()
                        .is_some_and(|eng| eng.to_lowercase().contains(needle))
            });
            let query_ok = q_norm.as_ref().is_none_or(|needle| {
                entry.corp_name.to_lowercase().contains(needle)
                    || entry
                        .corp_eng_name
                        .as_deref()
                        .is_some_and(|eng| eng.to_lowercase().contains(needle))
                    || entry.corp_code.to_lowercase().contains(needle)
                    || entry
                        .stock_code
                        .as_deref()
                        .is_some_and(|sc| sc.to_lowercase().contains(needle))
            });
            name_ok && query_ok
        })
        .collect()
}

/// Parses FTC records from raw XML, `PaginatedResult` JSON, JSON array, single JSON object,
/// or JSONL stream (`provenance` / `summary` lines skipped, `item` extracted).
pub fn parse_ftc_records_bytes(
    bytes: &[u8],
    op_hint: Option<&OperationSpec>,
) -> Result<Vec<BTreeMap<String, String>>> {
    if bytes.len() > MAX_FTC_INPUT_BYTES {
        return Err(EgroupError::ResponseTooLarge {
            limit: MAX_FTC_INPUT_BYTES,
            actual: bytes.len(),
        });
    }

    let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if without_bom.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(EgroupError::InvalidInput {
            field: "ftc_input".to_string(),
            reason: "FTC input is empty".to_string(),
        });
    }

    if looks_like_xml_bytes(bytes) {
        let spec = match op_hint {
            Some(s) => s,
            None => infer_ftc_spec_from_xml(bytes)?,
        };
        let payload = HttpResponsePayload {
            status: 200,
            content_type: None,
            body: bytes.to_vec(),
        };
        let page = parse_ftc_response(&payload, spec, &XmlParseLimits::default())?;
        return Ok(page.items);
    }

    if let Ok(value) = serde_json::from_slice::<Value>(without_bom) {
        return parse_ftc_json_value(value);
    }

    let text = std::str::from_utf8(without_bom).map_err(|err| EgroupError::InvalidInput {
        field: "ftc_input".to_string(),
        reason: format!("FTC input is not valid UTF-8 JSON/JSONL or XML: {err}"),
    })?;

    let mut records = Vec::new();
    for (line_idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(line).map_err(|err| EgroupError::InvalidInput {
            field: "ftc_input".to_string(),
            reason: format!("invalid FTC JSON/JSONL at line {}: {err}", line_idx + 1),
        })?;
        let Value::Object(mut obj) = val else {
            return Err(EgroupError::InvalidInput {
                field: "ftc_input".to_string(),
                reason: format!("expected JSON object at JSONL line {}", line_idx + 1),
            });
        };

        if let Some(record_type) = obj.get("record_type").and_then(Value::as_str) {
            match record_type {
                "provenance" | "summary" => continue,
                "item" => {
                    let inner = obj
                        .remove("item")
                        .or_else(|| obj.remove("data"))
                        .ok_or_else(|| EgroupError::InvalidInput {
                            field: "ftc_input".to_string(),
                            reason: format!(
                                "JSONL item line {} missing 'item' object",
                                line_idx + 1
                            ),
                        })?;
                    let Value::Object(inner_map) = inner else {
                        return Err(EgroupError::InvalidInput {
                            field: "ftc_input".to_string(),
                            reason: format!(
                                "JSONL item line {} 'item' field is not an object",
                                line_idx + 1
                            ),
                        });
                    };
                    records.push(json_object_to_string_map(&inner_map)?);
                    continue;
                }
                _ => {}
            }
        }

        records.push(json_object_to_string_map(&obj)?);
    }

    Ok(records)
}

fn parse_ftc_json_value(value: Value) -> Result<Vec<BTreeMap<String, String>>> {
    match value {
        Value::Array(items) => parse_ftc_json_array(items),
        Value::Object(mut map) => {
            if let Some(record_type) = map.get("record_type").and_then(Value::as_str) {
                match record_type {
                    "provenance" | "summary" => return Ok(Vec::new()),
                    "item" => {
                        let inner = map
                            .remove("item")
                            .or_else(|| map.remove("data"))
                            .ok_or_else(|| EgroupError::InvalidInput {
                                field: "ftc_input".to_string(),
                                reason: "JSONL item record missing 'item' object".to_string(),
                            })?;
                        let Value::Object(inner_map) = inner else {
                            return Err(EgroupError::InvalidInput {
                                field: "ftc_input".to_string(),
                                reason: "JSONL item 'item' field is not an object".to_string(),
                            });
                        };
                        return Ok(vec![json_object_to_string_map(&inner_map)?]);
                    }
                    _ => {}
                }
            }
            if let Some(items_val) = map.get("items") {
                let Value::Array(items) = items_val else {
                    return Err(EgroupError::InvalidInput {
                        field: "ftc_input".to_string(),
                        reason: "'items' field in FTC JSON must be an array".to_string(),
                    });
                };
                return parse_ftc_json_array(items.clone());
            }
            if map.contains_key("provenance") {
                return Err(EgroupError::InvalidInput {
                    field: "ftc_input".to_string(),
                    reason: "FTC JSON has 'provenance' without 'items' array".to_string(),
                });
            }
            Ok(vec![json_object_to_string_map(&map)?])
        }
        _ => Err(EgroupError::InvalidInput {
            field: "ftc_input".to_string(),
            reason: "FTC JSON must be an object, array, or {\"items\": [...]}".to_string(),
        }),
    }
}

fn parse_ftc_json_array(items: Vec<Value>) -> Result<Vec<BTreeMap<String, String>>> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Value::Object(map) = item else {
            return Err(EgroupError::InvalidInput {
                field: "ftc_input".to_string(),
                reason: "each entry in FTC JSON array must be an object".to_string(),
            });
        };
        out.push(json_object_to_string_map(&map)?);
    }
    Ok(out)
}

fn json_object_to_string_map(
    map: &serde_json::Map<String, Value>,
) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (k, v) in map {
        match v {
            Value::Null => {}
            Value::String(s) => {
                out.insert(k.clone(), s.clone());
            }
            Value::Number(n) => {
                out.insert(k.clone(), n.to_string());
            }
            Value::Bool(b) => {
                out.insert(k.clone(), b.to_string());
            }
            Value::Array(_) | Value::Object(_) => {
                return Err(EgroupError::InvalidInput {
                    field: "ftc_input".to_string(),
                    reason: format!("FTC record field '{k}' must be a scalar value"),
                });
            }
        }
    }
    Ok(out)
}

fn infer_ftc_spec_from_xml(bytes: &[u8]) -> Result<&'static OperationSpec> {
    let xml_str = decode_xml_bytes_strict(bytes, None)?;
    let mut reader = Reader::from_str(&xml_str);
    let mut depth = 0usize;
    let mut root_tag: Option<String> = None;
    let mut candidate_tags: Vec<String> = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                depth += 1;
                let tag = e.local_name().as_ref().to_string();
                if depth == 1 {
                    root_tag = Some(tag.clone());
                } else if depth <= 4 {
                    candidate_tags.push(tag);
                }
                if candidate_tags.len() >= 16 {
                    break;
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = e.local_name().as_ref().to_string();
                if depth == 0 {
                    root_tag = Some(tag);
                    break;
                }
                if depth < 4 {
                    candidate_tags.push(tag);
                }
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(EgroupError::XmlParse(format!(
                    "malformed FTC XML input: {err}"
                )));
            }
        }
    }

    if let Some(ref root) = root_tag {
        for spec in all_operations() {
            let op_no_api = spec.operation_path.strip_suffix("Api");
            if root == spec.root_tag || Some(root.as_str()) == op_no_api {
                return Ok(spec);
            }
        }
        if root == "response" {
            for tag in &candidate_tags {
                for spec in all_operations() {
                    if tag == spec.item_tag
                        || (spec.id == OperationId::HoldingProgCompStusList
                            && tag == "holdingProgCompStus")
                    {
                        return Ok(spec);
                    }
                }
            }
            if candidate_tags.iter().any(|t| t == "item") {
                return Ok(OperationId::AffiliationCompSttusList.spec());
            }
        }
    }

    Err(EgroupError::XmlParse(format!(
        "could not infer FTC operation from XML root {:?}; pass --operation explicitly",
        root_tag.as_deref().unwrap_or("<none>")
    )))
}

pub(crate) fn parse_dart_input_rejecting_corpcode_xml(
    bytes: &[u8],
) -> Result<Vec<DartCompanyRecord>> {
    if looks_like_xml_bytes(bytes) {
        if let Ok(decoded) = decode_xml_bytes_strict(bytes, None) {
            let preview_end = decoded
                .char_indices()
                .nth(2048)
                .map_or(decoded.len(), |(idx, _)| idx);
            let preview = &decoded[..preview_end];
            if preview.contains("corp_code") || preview.contains("<result>") {
                return Err(EgroupError::InvalidInput {
                    field: "dart_input".to_string(),
                    reason: "CORPCODE.xml does not contain jurir_no and cannot be used for join-dart; provide OpenDART company.json data instead".to_string(),
                });
            }
        } else {
            let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            let preview = String::from_utf8_lossy(&without_bom[..without_bom.len().min(2048)]);
            if preview.contains("corp_code") || preview.contains("<result>") {
                return Err(EgroupError::InvalidInput {
                    field: "dart_input".to_string(),
                    reason: "CORPCODE.xml does not contain jurir_no and cannot be used for join-dart; provide OpenDART company.json data instead".to_string(),
                });
            }
        }
    }
    parse_dart_companies_json(bytes)
}

fn validate_optional_output(
    workspace_root: &Path,
    output: Option<&Path>,
) -> Result<Option<PathBuf>> {
    match output {
        Some(path) => {
            if path.to_string_lossy().trim().is_empty() {
                return Err(EgroupError::InvalidInput {
                    field: "output".to_string(),
                    reason: "output path must not be blank or whitespace-only".to_string(),
                });
            }
            let safe = validate_safe_path(workspace_root, path)?;
            if safe.is_dir() {
                return Err(EgroupError::InvalidInput {
                    field: "output".to_string(),
                    reason: "output path points to an existing directory".to_string(),
                });
            }
            Ok(Some(safe))
        }
        None => Ok(None),
    }
}

pub(crate) fn build_cache_store(
    cli_cache_dir: Option<&Path>,
    workspace_root: &Path,
) -> Result<Option<CacheStore>> {
    let Some(dir) = resolve_cache_dir(cli_cache_dir, workspace_root)? else {
        return Ok(None);
    };
    if dir.exists() && !dir.is_dir() {
        return Err(EgroupError::InvalidInput {
            field: "cache_dir".to_string(),
            reason: format!(
                "cache path '{}' exists and is not a directory",
                dir.display()
            ),
        });
    }
    let store = CacheStore::new(CacheConfig {
        disk_cache_dir: Some(dir),
        workspace_root: Some(workspace_root.to_path_buf()),
        ..CacheConfig::default()
    })?;
    Ok(Some(store))
}

pub(crate) fn read_bounded_file(
    safe_path: &Path,
    max_bytes: usize,
    field: &str,
) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(safe_path).map_err(|err| EgroupError::InvalidInput {
        field: field.to_string(),
        reason: format!("failed to access input file: {err}"),
    })?;
    if !meta.is_file() {
        return Err(EgroupError::InvalidInput {
            field: field.to_string(),
            reason: "input path is not a regular file".to_string(),
        });
    }
    let file_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if file_len > max_bytes {
        return Err(EgroupError::ResponseTooLarge {
            limit: max_bytes,
            actual: file_len,
        });
    }
    std::fs::read(safe_path).map_err(|err| EgroupError::InvalidInput {
        field: field.to_string(),
        reason: format!("failed to read input file: {err}"),
    })
}

pub(crate) fn validate_yyyymm(field: &str, raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(EgroupError::InvalidInput {
            field: field.to_string(),
            reason: "must be 6-digit YYYYMM".to_string(),
        });
    }
    let year: u32 = trimmed[..4].parse().unwrap_or(0);
    let month: u32 = trimmed[4..6].parse().unwrap_or(0);
    if !(1900..=2100).contains(&year) || !(1..=12).contains(&month) {
        return Err(EgroupError::InvalidInput {
            field: field.to_string(),
            reason: "year must be 1900..=2100 and month must be 01..=12".to_string(),
        });
    }
    Ok(())
}

fn validate_csv_bom_flag(format: OutputFormat, csv_bom: bool) -> Result<()> {
    if csv_bom && format != OutputFormat::Csv {
        return Err(EgroupError::InvalidInput {
            field: "csv_bom".to_string(),
            reason: "--csv-bom is only valid with --format csv; JSON and JSONL outputs must remain UTF-8 without BOM".to_string(),
        });
    }
    Ok(())
}

fn emit_warnings(warnings: &[String], secrets: &[&SecretString]) {
    for w in warnings {
        let safe = redact_secrets(w, secrets);
        eprintln!("warning: {safe}");
    }
}

fn emit_output(
    content: &str,
    format: OutputFormat,
    csv_bom: bool,
    output_path: Option<&Path>,
    secrets: &[&SecretString],
) -> Result<()> {
    let redacted = if secrets.is_empty() {
        content.to_string()
    } else {
        match format {
            OutputFormat::Csv => redact_csv_cells(content, secrets)?,
            OutputFormat::Json => {
                if let Ok(mut value) = serde_json::from_str::<Value>(content) {
                    redact_json_value(&mut value, secrets);
                    serde_json::to_string_pretty(&value).map_err(|err| {
                        EgroupError::InvalidInput {
                            field: "output".to_string(),
                            reason: format!("failed to serialize redacted JSON output: {err}"),
                        }
                    })?
                } else {
                    redact_secrets(content, secrets)
                }
            }
            OutputFormat::Jsonl => {
                let mut lines = Vec::new();
                for raw_line in content.lines() {
                    if raw_line.trim().is_empty() {
                        continue;
                    }
                    if let Ok(mut value) = serde_json::from_str::<Value>(raw_line) {
                        redact_json_value(&mut value, secrets);
                        lines.push(serde_json::to_string(&value).map_err(|err| {
                            EgroupError::InvalidInput {
                                field: "output".to_string(),
                                reason: format!("failed to serialize redacted JSONL output: {err}"),
                            }
                        })?);
                    } else {
                        lines.push(redact_secrets(raw_line, secrets));
                    }
                }
                lines.join("\n")
            }
        }
    };
    let body_text = if redacted.is_empty() || redacted.ends_with('\n') {
        redacted
    } else {
        format!("{redacted}\n")
    };
    let final_text = if csv_bom && format == OutputFormat::Csv {
        format!("\u{feff}{body_text}")
    } else {
        body_text
    };

    if let Some(path) = output_path {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| EgroupError::InvalidInput {
                field: "output".to_string(),
                reason: format!("failed to create output parent directory: {err}"),
            })?;
        }
        std::fs::write(path, final_text.as_bytes()).map_err(|err| EgroupError::InvalidInput {
            field: "output".to_string(),
            reason: format!("failed to write output file: {err}"),
        })?;
    } else {
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(final_text.as_bytes())
            .and_then(|()| stdout.flush())
            .map_err(|err| EgroupError::InvalidInput {
                field: "stdout".to_string(),
                reason: format!("failed to write to stdout: {err}"),
            })?;
    }

    Ok(())
}

fn redact_csv_cells(content: &str, secrets: &[&SecretString]) -> Result<String> {
    if content.is_empty() {
        return Ok(String::new());
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(content.as_bytes());
    let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
    for record_res in reader.records() {
        let record = record_res.map_err(|err| EgroupError::InvalidInput {
            field: "output".to_string(),
            reason: format!("failed to parse CSV output for redaction: {err}"),
        })?;
        let cleaned: Vec<String> = record
            .iter()
            .map(|cell| {
                let redacted = redact_secrets(cell, secrets);
                sanitize_csv_cell(&redacted)
            })
            .collect();
        writer
            .write_record(&cleaned)
            .map_err(|err| EgroupError::InvalidInput {
                field: "output".to_string(),
                reason: format!("failed to serialize redacted CSV output: {err}"),
            })?;
    }
    let bytes = writer
        .into_inner()
        .map_err(|err| EgroupError::InvalidInput {
            field: "output".to_string(),
            reason: format!("failed to flush redacted CSV output: {err}"),
        })?;
    String::from_utf8(bytes).map_err(|err| EgroupError::InvalidInput {
        field: "output".to_string(),
        reason: format!("redacted CSV output is not valid UTF-8: {err}"),
    })
}
