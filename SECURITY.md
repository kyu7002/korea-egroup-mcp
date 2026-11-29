# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| `0.1.x` (`main`) | Yes |

## Reporting a Vulnerability

Please do **not** open a public GitHub issue with live exploit details, private corporate research data, real API responses, or API keys.

To report a security vulnerability privately:
1. Use GitHub **Security Advisories** ("Report a vulnerability") on this repository if enabled, or contact the repository maintainers directly through a private channel.
2. Include the affected version/commit, reproduction steps using **synthetic** inputs only, and potential impact.
3. Allow reasonable time for triage, patch verification, and coordinated disclosure before public discussion.

## Security Architecture & Guarantees

`korea-egroup-mcp` is designed as a read-only research tool with strict credential, network, filesystem, parser, and protocol boundaries:

### 1. Memory Safety & Read-Only Scope
- `#![forbid(unsafe_code)]` is enforced at the crate root (`src/lib.rs`, `src/main.rs`).
- All 5 MCP tools are read-only (`readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true`) and perform no mutations on upstream APIs.

### 2. Environment-Only Credential Handling & Zero-Leak Guarantees
- API keys are loaded **strictly from environment variables** (`src/security.rs`):
  - KFTC OpenAPI: `EGROUP_API_KEY` (fallback: `DATA_GO_KR_API_KEY`)
  - OpenDART (optional): `DART_API_KEY` (fallback: `OPENDART_API_KEY`)
- No CLI `--api-key` / `--service-key` / `--dart-key` / `--crtfc-key` flags exist, and no MCP tool accepts API key arguments (unknown tool arguments and credential-named keys such as `serviceKey`, `api_key`, or `crtfc_key` are actively rejected pre-flight without echoing values).
- Keys are wrapped in `SecretString`:
  - `Debug` and `Display` unconditionally render `[REDACTED]`.
  - `Serialize` and `Deserialize` are intentionally not implemented.
  - Control characters (`\0`, `\r`, `\n`) and empty values are rejected.
  - Underlying memory is zeroized on `Drop` (`zeroize`).
- Pre-parse CLI error handling (`src/main.rs`) scrubs accidental key values across 12 camelCase/snake_case flag spellings (`--api-key`, `--api_key`, `--apikey`, `--service-key`, `--service_key`, `--servicekey`, `--dart-key`, `--dart_key`, `--dartkey`, `--crtfc-key`, `--crtfc_key`, `--crtfckey`).
- Two-pass, idempotent `redact_secrets` (`src/security.rs`) strips `serviceKey=`, `ServiceKey=`, and `crtfc_key=` parameter values across both query strings (`?`/`&`) and URL fragments (`#`)—including delimiter-bearing secrets—without accumulating `[REDACTED]]]` on repeated passes, alongside raw, percent-encoded, double-percent-encoded, and form-urlencoded secret occurrences across outputs, provenance URLs, `manifest.jsonl`, and errors. JSON outputs and MCP responses additionally apply structural `redact_json_value` over JSON `String` leaves so short numeric or boolean secrets never corrupt JSON syntax.
- Network errors (`src/error.rs`) strip request URLs (`reqwest::Error::without_url()` plus `http(s)://` URL and sensitive query-label scrubbing across nested error causes) while preserving bounded transport error classification (`[connect]`, `[timeout]`, `[dns]`, etc.) and applying `redact_secrets`.

### 3. Network, TLS & Redirect Controls
- Exact HTTPS host allowlist (`src/security.rs`, `src/client.rs`):
  - `apis.data.go.kr` (port 443)
  - `opendart.fss.or.kr` (port 443)
- URLs with embedded `username`/`password`, non-HTTPS schemes, non-allowlisted hosts, or non-443 explicit ports are rejected by `validate_endpoint_url`.
- Scoped TLS >= 1.2 verification with `https_only(true)` and zero invalid-certificate/hostname bypasses (`src/client.rs`):
  - **KFTC (`apis.data.go.kr`)**: Preserves `rustls` (`ring` crypto provider + `rustls-platform-verifier`) with `tls_version_min(TLS_1_2)`.
  - **OpenDART (`opendart.fss.or.kr`)**: Uses scoped platform `native-tls` (`Schannel` on Windows, `Security.framework` on macOS, system `OpenSSL` + `openssl-probe` on Linux) with `tls_version_min(TLS_1_2)` and full OS/system X.509 chain and hostname validation, required because `opendart.fss.or.kr` rejects TLS 1.3 and negotiates TLS 1.2 non-ECDHE cipher suites (e.g. `DHE-RSA-AES128-SHA256`, `AES128-GCM-SHA256`) unsupported by `rustls`.
- HTTP redirects are blocked via `reqwest::redirect::Policy::none()` plus explicit 3xx status rejection (`EgroupError::RedirectBlocked`).
- Local loopback overrides (`EGROUP_TEST_FTC_BASE_URL`, `EGROUP_TEST_OPENDART_BASE_URL`) exist **only** when compiled with the non-default `test-loopback` feature and are absent from default release builds.

### 4. Filesystem Boundary Protection
- `validate_safe_path(workspace_root, candidate)` (`src/security.rs`) restricts `--output`, `--ftc-input`, `--dart-input`, `--cache-dir` / `EGROUP_CACHE_DIR`, and MCP `ftc_path` / `dart_path` / `cache_dir` inputs to canonical `std::env::current_dir()`:
  - Rejects empty or whitespace-only paths, NUL bytes, `..` traversal, UNC/device/verbatim prefixes, Windows Alternate Data Streams (`:`), raw backslashes in relative checks, non-existent escaping parents, paths traversing under existing regular files (`<file>/sub`, plus direct regular-file cache targets in `CacheStore::new` / `build_cache_store`), and symlinks resolving outside the canonical workspace root (note: a whitespace-only `EGROUP_CACHE_DIR` disables disk caching).

### 5. Resource, Parser, ZIP & CSV Safety Caps
- **HTTP & XML**: `10 MiB` default single-response cap (`ClientConfig::max_response_bytes`), `10 MiB` / depth `64` XML parser cap (`XmlParseLimits`), `64 MiB` local CLI/MCP input file cap.
- **Pagination & Rate Budgets** (`FetchBudget`): default `max_pages = 50`, `max_requests = 50`, `max_bytes = 50 MiB`, `rate_limit_per_sec = 10`.
- **OpenDART `corpCode.xml` ZIP Guards** (`ZipLimits`, `src/opendart.rs`):
  - `PK\x03\x04` magic-byte check + HTTP 200 XML error detection (`<result><status>...</status>`).
  - Defaults: `10 MiB` compressed, `64 MiB` uncompressed, `10` max entries, `100:1` max compression ratio.
  - Rejects ZIP-slip traversal paths, backslashes, drive colons, symlinks, encrypted entries, duplicate entries, overlapping entries, trailing multi-disk EOCD cloaking, duplicate critical extra fields (`0x0001` ZIP64, `0x7075` UnicodePath, `0x9901` AES), unlisted hidden local file headers, and Local-vs-Central header mismatches (`validate_header_consistency` + `enforce_header_consistency(true)`).
- **CSV Secret Redaction & Formula Neutralization** (`src/output.rs`, `src/cli.rs`): applies per-cell `redact_secrets` **before** `sanitize_csv_cell` and `csv::WriterBuilder` RFC 4180 quoting (preventing quote-bearing secrets from leaking through `""` doubling or corrupting CSV syntax), prepending `'` to formula triggers (`=`, `+`, `@`, control characters `< 0x20`, leading whitespace before triggers, and non-decimal `-` payloads) while preserving standalone `"-"` and pure negative decimals.

### 6. MCP Stdio Protocol Isolation
- `stdout` is strictly reserved for `rmcp::transport::stdio()` JSON-RPC 2.0 frames.
- All `tracing` diagnostics are directed exclusively to `std::io::stderr`.
