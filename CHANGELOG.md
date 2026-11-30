# Changelog

All notable changes to `korea-egroup-mcp` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-11-30

### Changed
- crates.io publication uses GitHub OIDC and short-lived credentials through Trusted Publishing. The MCP Registry job runs after the crate upload succeeds.
- Release archives include the installation and reference docs. The build checks their links and runs the extracted executable on all six targets.
- Release workflows pin external actions and the Rust toolchain, record build inputs, and normalize archive metadata. Windows release builds use deterministic PE link metadata.

### Fixed
- The MCP Registry manifest makes `EGROUP_API_KEY` optional at startup. Live KFTC queries continue to require a key.

## [0.1.0] - 2026-11-30

### Added
- **Public Package & Server Identity (`korea-egroup-mcp` / `korea_egroup_mcp`)**:
  - First public release candidate packaged as `korea-egroup-mcp` (CLI binary & MCP `serverInfo.name`) and `korea_egroup_mcp` (Rust library crate), preserving the 5 stable `egroup_*` MCP tool names, environment variable names, and CLI subcommand contracts.
- **Core 16-Operation KFTC Registry (`src/registry.rs`)**:
  - Typed `OperationId` enum and `OperationSpec` metadata covering all 15 Korea Fair Trade Commission (KFTC) Enterprise Group Portal OpenAPI services and 16 operations (`15091910`, `15091886`, `15091890`, `15091891`, `15091894`, `15091895`, `15091898`, `15091900`, `15091902`, `15093659`, `15093661`, `15093663`, `15093666` dual ops, `15091905`, `15091909`).
  - Verified URL exception #1 (`15091909` `holdingProgCompSttusList` → `holdingProgCompStusListApi` single `t`) and URL exception #2 (`15093666` `innerQotaEqltrmCmprList` → `innerQotaEqltrmCmprUnityListApi` and `innerQotaEqltrmCmprAssetsListApi`).
  - Pre-flight parameter validation (`YYYY`, `YYYYMM`, `YYYYMMDD` leap-year/calendar checks, 8-char `unityGrupCode`, 13-digit `jurirno`, 10-digit `bizrno`, `jobSeCode`, `pageNo`, `numOfRows` `1..=1000`), `15091902` post-`202305` cutoff metadata, and `15093659` legacy-name metadata.
- **Strict XML Engine, Pagination, Budget, Provenance & Opt-in Cache (`src/xml.rs`, `src/pagination.rs`, `src/budget.rs`, `src/provenance.rs`, `src/cache.rs`)**:
  - Support for all 3 XML response envelopes (`FlatOperationRoot`, `ResponseFlat`, `ResponseHeaderBodyItems`) and unified strict XML source decoding (`decode_xml_bytes_strict`, `looks_like_xml_bytes`) across CLI, KFTC API, and OpenDART (`UTF-8`, `UTF-16LE`/`UTF-16BE` with BOM, `EUC-KR` / `CP949` / `MS949` / `windows-949` / `uhc`; rejects BOM-vs-declaration and HTTP `charset`-vs-declaration conflicts, UTF-32, BOM-less UTF-16, and unlabelled legacy byte guessing; ignores non-declaration `<?xml-stylesheet ...?>` PIs).
  - 4-way response classification distinguishing HTTP `401`/`403` auth errors, gateway `<OpenAPI_ServiceResponse>` XML errors, service `resultCode != "00"` errors, and valid empty results (`resultCode == "00"` with `totalCount == 0`).
  - Lossless raw string preservation for all monetary values and identifiers alongside `parse_korean_decimal` (`rust_decimal`) and unit metadata.
  - Pagination anomaly detection (`pageNo`, `totalCount` mismatch, cross-page duplicates, premature truncation including single-page `pageNo > 1` zero-item truncation), `FetchBudget` defaults (`50` pages / `50` requests / `50 MiB` / `10 req/s`), `publicYmListApi` freshness checks (sharing caller remaining `FetchBudget` and degrading auxiliary failures/budget exhaustion into non-fatal redacted warnings), `Provenance` tracking, `moka` bounded in-memory TTL cache, and opt-in disk cache separating `raw/`, `derived/`, and `manifest.jsonl`.
- **DART Normalized Join & Opt-in OpenDART Client (`src/dart.rs`, `src/opendart.rs`, `src/client.rs`)**:
  - Strict offline 13-digit `jurirno` ↔ `jurir_no` join (`normalize_jurir_no`) preserving leading zeros on `corp_code`, `stock_code`, `bizrno`, and `unityGrupCode`.
  - Explicit `JoinStatus` reporting (`MatchedExact`, `MatchedRenamed`, `AmbiguousDuplicate`, `Unmatched`), strict Op 16 `cdpnyJurirno` subsidiary matching, `CORPCODE.xml` rejection in `join-dart`, and prohibition of corporate-name auto-joins.
  - Opt-in `OpenDartClient` supporting `company.json` and `corpCode.xml` ZIP extraction with scoped platform `native-tls` TLS 1.2+ transport (`Schannel` on Windows, `Security.framework` on macOS, system `OpenSSL` on Linux) for OpenDART non-ECDHE TLS 1.2 cipher interoperability while preserving `rustls` (`ring` + `rustls-platform-verifier`) for all KFTC `apis.data.go.kr` operations.
- **CLI & Output Formatters (`src/cli.rs`, `src/output.rs`, `src/main.rs`)**:
  - `clap` subcommands (`operations`, `public-ym`, `query`, `join-dart`, `lookup-dart company|corp-code`, `mcp`) with strict UTF-8 (no BOM) `JSON`, `JSONL`, and default `CSV` outputs, opt-in `--csv-bom` (`--format csv` only) for Microsoft Excel Hangul compatibility, provenance metadata, and CSV formula-injection neutralization.
- **Read-Only Dual-Era Stdio MCP Server (`src/mcp.rs`)**:
  - Official `rmcp 3.12` stdio MCP server (`#[tool_router]`, `#[tool_handler]`) exposing 5 read-only tools (`egroup_list_operations`, `egroup_get_public_ym`, `egroup_query`, `egroup_join_dart`, `egroup_lookup_opendart`), supporting both legacy MCP `2025-11-25` (`initialize` handshake) and modern MCP `2026-07-28` (`server/discover` + per-request inline `_meta`), with strict rejection of unknown/credential/cross-mode parameters and `stdout` JSON-RPC 2.0 isolation (`tracing` routed to `stderr`).
- **CI, Release Packaging, Documentation & Test Suites (`.github/workflows/ci.yml`, `.github/workflows/release.yml`, `docs/`)**:
  - Cross-platform GitHub Actions CI (`ubuntu-latest`, `windows-latest`, `macos-latest`) for stable Rust and MSRV `1.88`, `cargo-deny` license/source/advisory verification (`deny.toml`), and native OS/architecture release packaging with `SHA256SUMS.txt` (`.github/workflows/release.yml`).
  - Korean-primary `README.md`, English `README.en.md`, `docs/ENCODING.md`, `docs/COMPATIBILITY.md`, `docs/OFFICIAL_API_TERMS.md`, `THIRD_PARTY_NOTICES.md`, `SECURITY.md`, `CONTRIBUTING.md`, `.gitattributes`, `.editorconfig`, and `.env.example`.
  - 100% synthetic offline test suites (unit/integration tests, 288 opaque-box E2E tests in `tests/e2e_suite.rs`, Tier 5 adversarial regressions in `tests/tier5_adversarial.rs`, and audit regressions in `tests/release_audit_regressions.rs`) plus `#[ignore]` opt-in live smoke tests (`tests/live_smoke.rs`).

### Security
- Enforced `#![forbid(unsafe_code)]`, environment-only API key loading with `SecretString` drop zeroization, and 12-variant CLI parse error key scrubbing.
- Two-pass idempotent `redact_secrets` covering query strings (`?`/`&`), `#` URL fragments, and delimiter-bearing secrets without `[REDACTED]]]` accumulation, paired with structural `redact_json_value` over JSON `String` leaves and pre-escaping per-cell CSV secret redaction prior to `sanitize_csv_cell` and RFC 4180 quoting.
- Enforced `https_only(true)` and `tls_version_min(TLS_1_2)` with full certificate/hostname verification across both `TlsBackendKind::Rustls` (KFTC) and `TlsBackendKind::NativeTls` (OpenDART), exact host allowlists (`apis.data.go.kr`, `opendart.fss.or.kr`), `Policy::none()` redirect blocking, bounded `EgroupError::from_reqwest` error-chain classification (`[connect]`, `[timeout]`, `[dns]`, etc.) with `http(s)://` URL and sensitive parameter scrubbing, pre-encoded `serviceKey` double-encoding protection, and `validate_safe_path` workspace boundaries supporting Unicode paths.
- Hardened `zip 9.7.3` archive extraction (`>=9.7.3, <9.8.0` to preserve MSRV `1.88`) with `ArchiveOffset::Known(0)`, `validate_header_consistency()`, `enforce_header_consistency(true)`, trailing multi-disk EOCD / multi-EOCD cloaking rejection, and duplicate `0x0001` / `0x7075` / `0x9901` extra-field rejection.
