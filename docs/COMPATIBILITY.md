# Platform, TLS, protocol, and client compatibility

This page records what was verified for `v0.1.0` and where results depend on the operating system or MCP client.

## Platforms and TLS

- **KFTC (`apis.data.go.kr:443`)** uses `rustls 0.23` with `ring` and `rustls-platform-verifier`. It accepts TLS 1.2 or later.
- **OpenDART (`opendart.fss.or.kr:443`)** uses platform `native-tls 0.2` with TLS 1.2 or later. Prior OpenDART checks recorded non-ECDHE TLS 1.2 suites (for example, `DHE-RSA-AES128-SHA256` or `AES128-GCM-SHA256`). The project's `rustls` backend does not offer those suites. Both paths validate the server certificate and host name, restrict destination hosts, and reject HTTP redirects.

| Platform | Release target | Release runner | OpenDART TLS backend | Build and runtime inputs |
| --- | --- | --- | --- | --- |
| Windows x64 | `x86_64-pc-windows-msvc` | `windows-latest` | Schannel | MSVC toolset + Windows SDK for builds |
| Windows ARM64 | `aarch64-pc-windows-msvc` | `windows-11-arm` | Schannel | MSVC toolset + Windows SDK for builds |
| Linux x64 | `x86_64-unknown-linux-gnu` | `ubuntu-latest` | System OpenSSL | C toolchain, `pkg-config`, and `libssl-dev` for builds; GNU `glibc`, `libssl.so.3` / `libcrypto.so.3`, and `ca-certificates` at runtime |
| Linux ARM64 | `aarch64-unknown-linux-gnu` | `ubuntu-24.04-arm` | System OpenSSL | Same build and runtime inputs as Linux x64 |
| macOS Apple Silicon | `aarch64-apple-darwin` | `macos-latest` | Security.framework | Xcode Command Line Tools + macOS SDK for builds |
| macOS Intel | `x86_64-apple-darwin` | `macos-15-intel` | Security.framework | Xcode Command Line Tools + macOS SDK for builds |

The [v0.1.0 release workflow](https://github.com/kyu7002/korea-egroup-mcp/actions/runs/46284580396) built all six targets and ran `--version` and `operations --format json` before archiving. [Main CI](https://github.com/kyu7002/korea-egroup-mcp/actions/runs/46284489258) passed on Linux, macOS, and Windows, including the Rust 1.88 checks. The post-release audit checked the six published archive hashes and ran the downloaded Windows x64 and Linux x64 binaries offline. For the remaining four published binaries (Windows ARM64, Linux ARM64, macOS Apple Silicon, and macOS Intel), runtime evidence is the release workflow's native runner check; no minimum macOS or Windows version beyond those runner environments is claimed. [Installation and checksums](INSTALL.en.md)

### Measured GNU/Linux binary baseline (`v0.1.0`)

Inspection of the published `v0.1.0` GNU/Linux binaries (`readelf` / ELF `PT_INTERP`, `DT_NEEDED`, and `.gnu.version_r`) recorded:

- **`x86_64-unknown-linux-gnu`**: dynamic loader `/lib64/ld-linux-x86-64.so.2`; shared libraries `libssl.so.3`, `libcrypto.so.3`, `libgcc_s.so.1` (`GCC_3.0`, `GCC_3.3`, `GCC_4.2.0`), `libm.so.6` (`GLIBC_2.29`), `libc.so.6` (`GLIBC_2.2.5`–`GLIBC_2.34`), and `ld-linux-x86-64.so.2` (`GLIBC_2.3`); OpenSSL symbol requirement `OPENSSL_3.0.0`.
- **`aarch64-unknown-linux-gnu`**: dynamic loader `/lib/ld-linux-aarch64.so.1`; shared libraries `libssl.so.3`, `libcrypto.so.3`, `libgcc_s.so.1` (`GCC_3.0`, `GCC_3.3`, `GCC_4.2.0`), `libm.so.6` (`GLIBC_2.29`), `libc.so.6` (`GLIBC_2.17`–`GLIBC_2.34`), and `ld-linux-aarch64.so.1` (`GLIBC_2.17`); OpenSSL symbol requirement `OPENSSL_3.0.0`.
- **Clean-environment runtime verification (`x86_64-unknown-linux-gnu` `v0.1.0` extracted binary)**:
  - Passed `--version` and `operations --format json` (`count = 16`) in clean isolated rootfses on **AlmaLinux 9.9 Minimal** (`GNU libc 2.34`, `libssl.so.3` preinstalled), **Ubuntu 22.04.5 LTS** (`GLIBC 2.35`, `libssl3` preinstalled), **Debian 12 (`bookworm`)** once `libssl3` is installed (`debian:12-slim` omits `libssl.so.3` by default and fails dynamic loading until `libssl3` is added; install `ca-certificates` for live HTTPS), and **Ubuntu 24.04.1 LTS** (`GLIBC 2.39`, `OpenSSL 3.0.13`).
  - Failed dynamic loading as expected on **Ubuntu 20.04 LTS (`focal`)** (`GLIBC 2.31`, OpenSSL 1.1.1; missing `libssl.so.3` and `GLIBC_2.32`–`GLIBC_2.34`).
  - Minimum verified Linux x64 runtime baseline for the `v0.1.0` binary: GNU/Linux with **`glibc >= 2.34`** and **`OpenSSL >= 3.0.0`** (`libssl.so.3` and `libcrypto.so.3`, plus `ca-certificates` for live HTTPS).
  - Linux ARM64 shares the same `GLIBC_2.34` and `OPENSSL_3.0.0` ELF symbol floor, while clean-rootfs execution on ARM64 hardware was not re-run locally on an x86_64 host. Future Linux release builds record their exact ELF loader, `DT_NEEDED`, and `GLIBC_*` / `OPENSSL_*` symbol versions per target in `build-inputs-<target>.json` because newer runner images can raise the linked `glibc` ceiling.

### Release packaging, pinned build inputs, and reproducibility status

- **Published `v0.1.0` vs. candidate archives**: Published `v0.1.0` archives include the executable, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `README.md`, and `README.en.md` and smoke-tested the binary before archiving. The candidate release workflow (`.github/workflows/release.yml` and `.github/scripts/package_release.py`) preserves the 13 public release asset names while bundling all archive-relative repository docs (`SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `deny.toml`, and `docs/*.md`), validating relative links and heading anchors after extraction, and running `--version` and `operations --format json` on the extracted executable in all six target jobs.
- **Pinned workflow inputs and release guard**: Release and publication workflows pin external GitHub Actions to verified 40-character upstream commit SHAs and pin the release/publication Rust toolchain to **`1.99.1`** (`Cargo.lock` locked; `Cargo.toml` MSRV remains **`1.88`**). Each target job records runner OS/image metadata, `rustc -vV`, C compiler/linker, platform SDK/OpenSSL/ELF inputs, executable SHA-256, and archive SHA-256 in `build-inputs-<target>.json` (consolidated into `BUILD_INPUTS.json` inside the `release-bundle-sha256` workflow artifact). GitHub Release publication runs only on tag `push` events (`refs/tags/v*.*.*`), never on manual `workflow_dispatch` runs (even when dispatched from a tag ref).
- **Deterministic archives vs. cross-run binary reproducibility**: Both `.tar.gz` and `.zip` outputs normalize timestamps from the source commit (`SOURCE_DATE_EPOCH`), sort member paths in UTF-8 byte order, normalize ownership/permissions (`0:0`, `0755` for directories and the executable, `0644` for docs) and compression headers (`gzip` `MTIME=0` with empty filename; `ZIP` UTC DOS timestamp and Unix external attributes), and verify byte-for-byte identity across two clean-directory builds per target. **Independent cross-run binary reproducibility across two separate nonpublishing GitHub Actions runs per target has not yet been confirmed**; compare `executable_sha256` and `archive_sha256` in `BUILD_INPUTS.json` across two nonpublishing runs before claiming reproducible binaries.

> [!IMPORTANT]
> A system crypto policy that disallows the TLS 1.2 suites offered by OpenDART can prevent live OpenDART lookups. Keep certificate verification and the system policy enabled. KFTC requests use their own TLS client. Offline joins with existing `company.json` data require no TLS connection.

## Rust toolchain and MSRV

- **Declared MSRV**: Rust **`1.88`** (`edition = "2024"`, `Cargo.toml`).
- **Locked Dependency Bound (`zip`)**: `zip` is pinned to `>=9.7.3, <9.8.0` (`9.7.3` in `Cargo.lock`) because `zip >= 9.8.0` raised MSRV to `1.89`. All archive header-consistency, multi-EOCD cloaking, and duplicate extra-field protections from `zip 9.8.2`/`9.9.0` are enforced directly in `src/opendart.rs`.
- **Verification**: Verified locally with `cargo +1.88.0 check --locked --all-targets --all-features` and `cargo +1.88.0 check --locked --all-targets`, plus current `stable` Rust.

---

## MCP protocol lifecycle (`rmcp 3.12.0`)

`korea-egroup-mcp mcp` runs over newline-delimited UTF-8 (no BOM) stdio JSON-RPC 2.0 and supports both MCP protocol eras defined in [MCP Versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning):

| MCP Protocol Version | Wire Lifecycle | Negotiation Behavior | Verification Status |
|---|---|---|---|
| `2025-11-25` *(and `2024-11-05`, `2025-03-26`, `2025-06-18`)* | Stateful `initialize` request → `notifications/initialized` → `tools/list` / `tools/call` | Echoes requested version (e.g. `"2025-11-25"`) and `serverInfo.name = "korea-egroup-mcp"` | **Verified** (synthetic binary stdio E2E + live authenticated read-only smoke) |
| `2026-07-28` *(SEP-2567 `NO_INITIALIZE`)* | Handshake-less `server/discover` + per-request `_meta` (`io.modelcontextprotocol/protocolVersion: "2026-07-28"`, `io.modelcontextprotocol/clientCapabilities: {}`) | Lists `"2026-07-28"` in `supportedVersions` and executes `tools/list` & `tools/call` directly without `initialize` | **Verified** (synthetic binary stdio E2E + live authenticated read-only smoke without `initialize` fallback) |
| Legacy `initialize` offering `"2026-07-28"` | Client sends stateful `initialize` with `protocolVersion: "2026-07-28"` | Negotiates down to `"2025-11-25"` (`LATEST_WITH_INITIALIZE`) per SEP-2567 transition rule | **Verified** in `tests/mcp_stdio_e2e.rs` & `tests/release_audit_regressions.rs` (classified as `2025-11-25` fallback, not native `2026-07-28`) |
| Unknown version (e.g. `"1999-01-01"`) | Inline `_meta` with unsupported version | Returns JSON-RPC `-32022` (`Unsupported protocol version`) and keeps session healthy for subsequent valid requests | **Verified** in `tests/release_audit_regressions.rs` |

---

## MCP clients

| Client or surface | Scope of verification |
| --- | --- |
| Direct stdio against the published Windows x64 binary | `initialize` with `2025-11-25` and `server/discover` with `2026-07-28` each returned the same five tools from `tools/list`. This audit ran without API keys. |
| Google Antigravity CLI | [Configuration documentation](https://antigravity.google/docs/cli/mcp/) checked. The earlier project record also reports a CLI syntax check with `agy 1.5.20`. |
| OpenAI Codex CLI | [Configuration documentation](https://developers.openai.com/codex/mcp) checked. |
| Anthropic Claude Code | [Configuration documentation](https://code.claude.com/docs/en/mcp) checked. |

The current audit used a direct stdio harness. Client setup examples are in the [installation guide](INSTALL.en.md).

## API coverage and prior live checks

- **Synthetic fixtures for all 16 KFTC operations and OpenDART**:
  - Every one of the 15 KFTC services / 16 operations (`01`–`16`), all 3 XML response envelopes, URL exceptions (`15091909` `holdingProgCompStusListApi`, `15093666` dual operations), post-`202305` cutoff warning (`15091902`), conditional field omissions, pagination anomalies, EUC-KR/CP949/UTF-16/UTF-8 encodings, 13-digit DART joins, and OpenDART `company.json` + `corpCode.xml` ZIP security guards are tested offline in `cargo test --locked --all-features`.
- **Prior targeted authenticated smoke test reported by the project**:
  - Live read-only smoke against official production endpoints (`apis.data.go.kr` via `rustls` and `opendart.fss.or.kr` via `native-tls`) verifies `egroup_list_operations` (16 operations), `egroup_get_public_ym` (`publicYmListApi`), multi-page `egroup_query` (`appnGroupAffiListApi`, `financeCompSttusListApi`, `stockholderCompSttusListApi`), and `egroup_lookup_opendart` (`company.json` 13-digit `jurir_no` legal-ID verification) over both MCP `2025-11-25` and native handshake-less MCP `2026-07-28` with no credential values in the recorded output.
  - Remaining KFTC operations share the identical `EgroupHttpClient`, `build_endpoint_url`, `decode_xml_bytes_strict`, `parse_ftc_response`, and `fetch_all_pages` code path and are opt-in testable via `korea-egroup-mcp query` or `tests/live_smoke.rs` using an operator's authorized `data.go.kr` key.
