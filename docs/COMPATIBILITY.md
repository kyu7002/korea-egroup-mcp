# Platform, TLS, Protocol & Client Compatibility (`COMPATIBILITY`)

This document records the verified operating system, TLS transport, Rust MSRV, Model Context Protocol (MCP) version, and client compatibility matrix for `korea-egroup-mcp` `v0.1.0`.

---

## 1. Operating Systems, Architectures & TLS Backends

`korea-egroup-mcp` uses **scoped dual-TLS backends** (`TlsBackendKind` in `src/client.rs`) so each upstream Korean government endpoint uses a compatible, verified TLS >= 1.2 stack without lowering security controls:

- **KFTC Enterprise Group Portal (`apis.data.go.kr:443`)**: Pure-Rust `rustls 0.23` (`ring` crypto provider + `rustls-platform-verifier`), TLS 1.2 / 1.3, `https_only(true)`, `Policy::none()`, exact host allowlist.
- **FSS OpenDART (`opendart.fss.or.kr:443`, optional)**: Scoped platform `native-tls 0.2`, `tls_version_min(TLS_1_2)`, full X.509 certificate chain and hostname verification, `https_only(true)`, `Policy::none()`, exact host allowlist.
  - *Why OpenDART uses `native-tls`*: `opendart.fss.or.kr` rejects TLS 1.3 (`ProtocolVersion` alert) and rejects all `TLS_ECDHE_*` TLS 1.2 suites (`HandshakeFailure`), negotiating non-ECDHE TLS 1.2 cipher suites (`DHE-RSA-AES128-SHA256`, `DHE-RSA-AES128-GCM-SHA256`, `AES128-GCM-SHA256`, `AES128-SHA256`) that neither `rustls/ring` nor `rustls/aws-lc-rs` exposes.

| Platform | Release Target Triple | GitHub Runner | KFTC TLS | OpenDART TLS | Extra Build / Runtime Prerequisites | Verification Status |
|---|---|---|---|---|---|---|
| Windows x64 | `x86_64-pc-windows-msvc` | `windows-latest` | `rustls` (`ring`) | OS `Schannel` | None | **Locally verified** (Rust `1.88.0` MSRV & `stable`, offline + live authenticated smoke); remote CI pending |
| Windows ARM64 | `aarch64-pc-windows-msvc` | `windows-11-arm` | `rustls` (`ring`) | OS `Schannel` | None | Release workflow configured (pending remote CI execution) |
| Linux x64 | `x86_64-unknown-linux-gnu` | `ubuntu-latest` | `rustls` (`ring`) | System `OpenSSL` (`openssl-probe`) | Build: `pkg-config`, `libssl-dev` / `openssl-devel`; Runtime: `libssl` (OpenSSL 3.x), `ca-certificates` | CI & release workflow configured (pending remote CI execution) |
| Linux ARM64 | `aarch64-unknown-linux-gnu` | `ubuntu-24.04-arm` | `rustls` (`ring`) | System `OpenSSL` (`openssl-probe`) | Build: `pkg-config`, `libssl-dev` / `openssl-devel`; Runtime: `libssl` (OpenSSL 3.x), `ca-certificates` | Release workflow configured (pending remote CI execution) |
| macOS Apple Silicon | `aarch64-apple-darwin` | `macos-latest` | `rustls` (`ring`) | Apple `Security.framework` | None | CI & release workflow configured (pending remote CI execution) |
| macOS Intel | `x86_64-apple-darwin` | `macos-15-intel` | `rustls` (`ring`) | Apple `Security.framework` | None | Release workflow configured (pending remote CI execution) |

> **Hardened OS Cipher Policy Note**: If an enterprise workstation or container disables all non-ECDHE TLS 1.2 cipher suites at the OS / OpenSSL policy level, live `lookup-dart` / `egroup_lookup_opendart` handshakes to `opendart.fss.or.kr` cannot complete until upstream enables `ECDHE` or TLS 1.3. All 16 KFTC operations (`rustls`) and offline `join-dart` / `egroup_join_dart` remain unaffected.

---

## 2. Rust Toolchain & MSRV

- **Declared MSRV**: Rust **`1.88`** (`edition = "2024"`, `Cargo.toml`).
- **Locked Dependency Bound (`zip`)**: `zip` is pinned to `>=9.7.3, <9.8.0` (`9.7.3` in `Cargo.lock`) because `zip >= 9.8.0` raised MSRV to `1.89`. All archive header-consistency, multi-EOCD cloaking, and duplicate extra-field protections from `zip 9.8.2`/`9.9.0` are enforced directly in `src/opendart.rs`.
- **Verification**: Verified locally with `cargo +1.88.0 check --locked --all-targets --all-features` and `cargo +1.88.0 check --locked --all-targets`, plus current `stable` Rust.

---

## 3. MCP Protocol Lifecycle Compatibility (`rmcp 3.12.0`)

`korea-egroup-mcp mcp` runs over newline-delimited UTF-8 (no BOM) stdio JSON-RPC 2.0 and supports both MCP protocol eras defined in [MCP Versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning):

| MCP Protocol Version | Wire Lifecycle | Negotiation Behavior | Verification Status |
|---|---|---|---|
| `2025-11-25` *(and `2024-11-05`, `2025-03-26`, `2025-06-18`)* | Stateful `initialize` request → `notifications/initialized` → `tools/list` / `tools/call` | Echoes requested version (e.g. `"2025-11-25"`) and `serverInfo.name = "korea-egroup-mcp"` | **Verified** (synthetic binary stdio E2E + live authenticated read-only smoke) |
| `2026-07-28` *(SEP-2567 `NO_INITIALIZE`)* | Handshake-less `server/discover` + per-request `_meta` (`io.modelcontextprotocol/protocolVersion: "2026-07-28"`, `io.modelcontextprotocol/clientCapabilities: {}`) | Lists `"2026-07-28"` in `supportedVersions` and executes `tools/list` & `tools/call` directly without `initialize` | **Verified** (synthetic binary stdio E2E + live authenticated read-only smoke without `initialize` fallback) |
| Legacy `initialize` offering `"2026-07-28"` | Client sends stateful `initialize` with `protocolVersion: "2026-07-28"` | Negotiates down to `"2025-11-25"` (`LATEST_WITH_INITIALIZE`) per SEP-2567 transition rule | **Verified** in `tests/mcp_stdio_e2e.rs` & `tests/release_audit_regressions.rs` (classified as `2025-11-25` fallback, not native `2026-07-28`) |
| Unknown version (e.g. `"1999-01-01"`) | Inline `_meta` with unsupported version | Returns JSON-RPC `-32022` (`Unsupported protocol version`) and keeps session healthy for subsequent valid requests | **Verified** in `tests/release_audit_regressions.rs` |

---

## 4. MCP Client Compatibility Status

| Client / Environment | Status | Evidence Scope & Notes |
|---|---|---|
| Direct Stdio JSON-RPC Harness (`2025-11-25` & `2026-07-28`) | **Executed & Verified** | Automated synthetic E2E suites + live authenticated read-only stdio smoke on Windows x64 (`korea-egroup-mcp mcp`) |
| Google Antigravity (`agy` / `mcp_config.json`) | **CLI syntax & config schema verified** | Verified against installed `agy 1.5.20` (`agy mcp add --env ... korea-egroup-mcp korea-egroup-mcp mcp`) and [official Antigravity MCP docs](https://antigravity.google/docs/mcp) |
| OpenAI Codex CLI (`~/.codex/config.toml` / `.codex/config.toml`) | **Document-only (untested live client)** | Configuration syntax (`[mcp_servers.korea_egroup_mcp]`, `env_vars`) cross-checked against [official Codex MCP docs](https://developers.openai.com/codex/mcp); Codex agent was not invoked |
| Anthropic Claude Code / Claude Desktop (`claude mcp add`, `.mcp.json`) | **Document-only (untested live client)** | Configuration syntax (`claude mcp add --transport stdio ... -- korea-egroup-mcp mcp`, `.mcp.json`) cross-checked against [official Claude Code MCP docs](https://code.claude.com/docs/en/mcp); Claude agent was not invoked |

---

## 5. API Endpoint Coverage: Synthetic Fixtures vs. Live Smoke

- **100% Synthetic Fixture Coverage (All 16 KFTC Operations + OpenDART)**:
  - Every one of the 15 KFTC services / 16 operations (`01`–`16`), all 3 XML response envelopes, URL exceptions (`15091909` `holdingProgCompStusListApi`, `15093666` dual operations), post-`202305` cutoff warning (`15091902`), conditional field omissions, pagination anomalies, EUC-KR/CP949/UTF-16/UTF-8 encodings, 13-digit DART joins, and OpenDART `company.json` + `corpCode.xml` ZIP security guards are tested offline in `cargo test --locked --all-features`.
- **Live Authenticated Read-Only Smoke (Targeted Verification)**:
  - Live read-only smoke against official production endpoints (`apis.data.go.kr` via `rustls` and `opendart.fss.or.kr` via `native-tls`) verifies `egroup_list_operations` (16 operations), `egroup_get_public_ym` (`publicYmListApi`), multi-page `egroup_query` (`appnGroupAffiListApi`, `financeCompSttusListApi`, `stockholderCompSttusListApi`), and `egroup_lookup_opendart` (`company.json` 13-digit `jurir_no` legal-ID verification) over both MCP `2025-11-25` and native handshake-less MCP `2026-07-28` with zero credential echo.
  - Remaining KFTC operations share the identical `EgroupHttpClient`, `build_endpoint_url`, `decode_xml_bytes_strict`, `parse_ftc_response`, and `fetch_all_pages` code path and are opt-in testable via `korea-egroup-mcp query` or `tests/live_smoke.rs` using an operator's authorized `data.go.kr` key.
