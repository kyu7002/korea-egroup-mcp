# korea-egroup-mcp

MCP Registry name: `mcp-name: io.github.kyu7002/korea-egroup-mcp`

**Language / 언어**: [한국어 (README.md)](README.md) | **English**

`MIT License` · `Rust 1.88+ (Edition 2024)` · `MCP 2025-11-25 & 2026-07-28` · `#![forbid(unsafe_code)]`

Independent, open-source Rust CLI and read-only stdio MCP server for all **15 services and 16 operations** of the **Korea Fair Trade Commission (KFTC, 공정거래위원회 기업집단포털)** public REST/XML OpenAPI (`https://apis.data.go.kr/1130000`), paired with strict 13-digit **DART (`jurirno` ↔ `jurir_no`)** corporate registration joining and optional **OpenDART** lookups.

> [!IMPORTANT]
> **Unofficial & Non-Affiliation Notice**: `korea-egroup-mcp` is an **unofficial, independent** clean-room open-source software tool built from official `data.go.kr`, KFTC `.docx` / Swagger, and FSS OpenDART specifications. It is **not** affiliated with, endorsed by, or certified by the Korea Fair Trade Commission (KFTC), the Ministry of the Interior and Safety (`data.go.kr`), or the Financial Supervisory Service (FSS OpenDART). Source code is licensed under the [MIT License](LICENSE); any data retrieved at runtime using your own API keys remains subject to upstream portal terms ([docs/OFFICIAL_API_TERMS.md](docs/OFFICIAL_API_TERMS.md)).

---

## Key Highlights

- **Complete 15-Service / 16-Operation KFTC Coverage**: Static typed `OperationId` registry covering enterprise group overview, assets, affiliates, financials, executives, shareholders, monthly affiliation changes, circular shareholding, internal transactions, and holding companies—including verified URL exceptions (`holdingProgCompStusListApi`, `innerQotaEqltrmCmpr*`) and pre-flight parameter validation.
- **5 Read-Only MCP Tools Covering 16 API Operations**: Exposes 5 focused, read-only tools (`egroup_list_operations`, `egroup_get_public_ym`, `egroup_query`, `egroup_join_dart`, `egroup_lookup_opendart`) instead of 16 fragmented tool schemas.
- **Strict Unified XML Decoding & Lossless Provenance**: Canonical `decode_xml_bytes_strict` decoder (`UTF-8`, BOM-tagged `UTF-16LE`/`BE`, `EUC-KR`/`CP949`/`MS949`) that rejects BOM-vs-declaration and HTTP `charset`-vs-declaration conflicts and forbids heuristic byte guessing; preserves all monetary strings and leading-zero identifiers verbatim with SHA-256 provenance, strict UTF-8 (no BOM) outputs, and opt-in `--csv-bom` for Excel ([docs/ENCODING.md](docs/ENCODING.md)).
- **Exact 13-Digit DART Corporate Registration Join**: Joins FTC `jurirno` with OpenDART `company.json` `jurir_no` strictly on normalized 13-digit ASCII numbers (`MatchedExact`, `MatchedRenamed`, `AmbiguousDuplicate`, `Unmatched`) and **never** auto-joins by corporate name.
- **Scoped Dual-TLS 1.2+ & Hardened Security**: Preserves pure-Rust `rustls` (`ring` + `rustls-platform-verifier`) for KFTC (`apis.data.go.kr`) and scopes OS/platform `native-tls` strictly to OpenDART (`opendart.fss.or.kr`) for non-ECDHE TLS 1.2 cipher interoperability—with full certificate/hostname validation, `Policy::none()` redirect blocking, environment-only `SecretString` credentials, `validate_safe_path` workspace boundaries, and hardened `zip 9.7.3` consistency/EOCD guards.

---

## Architecture

```mermaid
flowchart LR
  Client["MCP Client (AGY / Codex / Claude)"] -- "stdio JSON-RPC 2.0 (UTF-8)" --> MCP["korea-egroup-mcp (5 Read-Only Tools)"]
  CLI["CLI User"] -- "CLI Subcommands" --> Core["Shared Core (16-Op Registry · Strict XML · Budget · Redactor)"]
  MCP --> Core
  Core -- "HTTPS TLS 1.2+ (rustls)" --> FTC["KFTC Enterprise Group OpenAPI (apis.data.go.kr)"]
  Core -- "HTTPS TLS 1.2+ (native-tls, optional)" --> DART["FSS OpenDART API (opendart.fss.or.kr)"]
  Core -. "Opt-in Cache / Offline Join" .-> FS["Workspace Files (raw / derived / JSON / CSV)"]
```

### 5 MCP Tools vs. 16 KFTC API Operations

| Layer | Count | Role |
|---|---|---|
| **MCP Tools (`egroup_*`)** | **5** | Agent-facing read-only tools (`egroup_list_operations`, `egroup_get_public_ym`, `egroup_query`, `egroup_join_dart`, `egroup_lookup_opendart`) |
| **KFTC OpenAPI Operations** | **16** (15 services) | Upstream endpoints selected via `operation` in `egroup_query` (or `korea-egroup-mcp query <OPERATION>`) |

---

## Quick Start & Installation

### 1. Platform Prerequisites (MSRV: Rust `1.88+`, Edition `2024`)

- **Windows (`x86_64` / `ARM64`) & macOS (`Apple Silicon` / `Intel`)**: Uses `rustls` for KFTC and built-in OS TLS (`Schannel` on Windows, `Security.framework` on macOS) for OpenDART—requires **no** external OpenSSL, `perl`, or `nasm`.
- **Linux (`x86_64` / `ARM64`)**: Links system OpenSSL dynamically for OpenDART `native-tls`; install `pkg-config`, OpenSSL headers, and CA certificates:
  ```bash
  # Debian / Ubuntu
  sudo apt-get update && sudo apt-get install -y pkg-config libssl-dev ca-certificates

  # Fedora / RHEL
  sudo dnf install -y pkgconf-pkg-config openssl-devel ca-certificates
  ```

### 2. Build or Install from Source

```bash
# Build optimized release binary (target/release/korea-egroup-mcp[.exe])
cargo build --release --locked

# Or install into ~/.cargo/bin
cargo install --path . --locked

# Verify offline operation registry (no API key required)
korea-egroup-mcp --version
korea-egroup-mcp operations --format json
```

### 3. Packages and prebuilt binaries

Once the requested version is listed on [crates.io](https://crates.io/crates/korea-egroup-mcp), install it with Cargo. Linux users must first install the OpenSSL build prerequisites listed above.

```bash
cargo install korea-egroup-mcp --version 0.1.0 --locked
```

To install without a Rust compiler, use the platform-specific archives published on [GitHub Releases](https://github.com/kyu7002/korea-egroup-mcp/releases), verify the archive against `SHA256SUMS.txt`, and place the executable on your PATH. If the release assets are not yet available, use the source-build instructions.

MCP Registry identifier: `io.github.kyu7002/korea-egroup-mcp`. Check publication status in the [official Registry](https://registry.modelcontextprotocol.io/) and on the package page above. Homebrew and winget packages are not provided.

### 4. API Keys & Environment Variables

API keys are read **exclusively from process environment variables**. There are no CLI key flags, no MCP tool key parameters, and **no automatic `.env` file loading** (see [`.env.example`](.env.example)).

| Variable | Purpose | Required |
|---|---|---|
| `EGROUP_API_KEY` | KFTC `data.go.kr` OpenAPI key (primary) | Required for live KFTC queries |
| `DATA_GO_KR_API_KEY` | KFTC `data.go.kr` OpenAPI key (fallback) | Alternative to `EGROUP_API_KEY` |
| `DART_API_KEY` | FSS OpenDART `crtfc_key` (primary) | Optional (`lookup-dart` / `egroup_lookup_opendart` only) |
| `OPENDART_API_KEY` | FSS OpenDART `crtfc_key` (fallback) | Optional alternative to `DART_API_KEY` |
| `EGROUP_CACHE_DIR` | Opt-in workspace-relative disk cache directory | Optional (disabled by default) |

```powershell
# Windows PowerShell
$env:EGROUP_API_KEY = "your-data-go-kr-key"
$env:DART_API_KEY = "your-optional-opendart-key"
```

```bash
# Linux / macOS
export EGROUP_API_KEY="your-data-go-kr-key"
export DART_API_KEY="your-optional-opendart-key"
```

> **Decoding vs. Encoding Keys**: Both raw Decoding keys and pre-percent-encoded Encoding keys issued by `data.go.kr` are supported automatically without double-encoding (`is_pre_percent_encoded`).

---

## MCP Client Configuration

### 1. Google Antigravity (AGY) — *CLI Syntax & Config Schema Verified* ([Official Docs](https://antigravity.google/docs/mcp))

Add to `<workspace>/.agents/mcp_config.json` or `~/.gemini/config/mcp_config.json`:

```json
{
  "mcpServers": {
    "korea-egroup-mcp": {
      "command": "korea-egroup-mcp",
      "args": ["mcp"],
      "cwd": "/path/to/your/workspace",
      "env": {
        "EGROUP_API_KEY": "your-data-go-kr-key",
        "DART_API_KEY": "your-optional-opendart-key"
      }
    }
  }
}
```

Or via Antigravity CLI (`agy mcp add` — flags precede `<name>`):

```bash
agy mcp add --env EGROUP_API_KEY=your-data-go-kr-key korea-egroup-mcp korea-egroup-mcp mcp
```

### 2. OpenAI Codex CLI — *Document-Only Reference (Untested Live Client)* ([Official Docs](https://developers.openai.com/codex/mcp))

In `~/.codex/config.toml` or `.codex/config.toml` (using `env_vars` avoids storing plaintext keys on disk):

```toml
[mcp_servers.korea_egroup_mcp]
command = "korea-egroup-mcp"
args = ["mcp"]
cwd = "/path/to/your/workspace"
env_vars = ["EGROUP_API_KEY", "DATA_GO_KR_API_KEY", "DART_API_KEY", "OPENDART_API_KEY"]
startup_timeout_sec = 15
tool_timeout_sec = 60
```

### 3. Anthropic Claude Code / Claude Desktop — *Document-Only Reference (Untested Live Client)* ([Official Docs](https://code.claude.com/docs/en/mcp))

```bash
claude mcp add --transport stdio --env EGROUP_API_KEY=your-data-go-kr-key korea-egroup-mcp -- korea-egroup-mcp mcp
```

Project `.mcp.json` with environment variable expansion (never commit real keys):

```json
{
  "mcpServers": {
    "korea-egroup-mcp": {
      "type": "stdio",
      "command": "korea-egroup-mcp",
      "args": ["mcp"],
      "env": {
        "EGROUP_API_KEY": "${EGROUP_API_KEY}"
      }
    }
  }
}
```

---

## Compatibility Summary

Full details are documented in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md).

| Area | Scope | Verification Status |
|---|---|---|
| **MCP Protocols** | Legacy `2025-11-25` (`initialize`) & modern `2026-07-28` (`server/discover` + inline `_meta`) | **Executed & Verified** (synthetic E2E + Windows x64 live authenticated read-only smoke) |
| **Local Build & Tests (Windows x64)** | Rust `stable` & MSRV `1.88.0`, KFTC `rustls` + OpenDART `Schannel` | **Executed & Verified** (`fmt`, `clippy -D warnings`, `cargo test`, `cargo-deny`, LSP diagnostics) |
| **Cross-Platform CI (Linux / macOS / Windows)** | GitHub Actions `stable` + MSRV `1.88` + 6-target release workflow | **Configured (Pending remote CI execution)** |
| **MCP Clients** | AGY (`agy 1.5.20` syntax verified), Codex CLI, Claude Code | Codex & Claude are **document/protocol-reviewed only (untested live clients)** |

---

## 5 Read-Only MCP Tools & Synthetic Example

All tools set `readOnlyHint: true`, `destructiveHint: false`, and `idempotentHint: true`. Unknown tool parameters, cross-mode OpenDART arguments, and credential-named arguments (`serviceKey`, `api_key`, `crtfc_key`, etc.) are rejected pre-flight (`invalid_input`) without echoing values.

| Tool Name | Key Required | Primary Parameters (`snake_case` + `camelCase` aliases) | Description |
|---|---|---|---|
| `egroup_list_operations` | None | `filter` | Lists all 15 KFTC services / 16 operations, parameter rules, unit notes, and caveats |
| `egroup_get_public_ym` | KFTC key | `job_se_code` (`0001`/`0003`), `presentn_year` (`YYYY`), `check_ym` (`YYYYMM`) | Discovers available disclosure periods (`othbcYm`) via `publicYmListApi` |
| `egroup_query` | KFTC key | `operation`, `presentn_year`/`presentn_ym`, `unity_grup_code`, `jurirno`, `bizrno`, `fetch_all`, `check_freshness` | Queries any of the 16 KFTC operations with lossless strings and SHA-256 `provenance` |
| `egroup_join_dart` | None | `ftc_path` XOR `ftc_records`, `dart_path` XOR `dart_companies` | Offline normalized 13-digit `jurirno` ↔ `jurir_no` join (rejects `CORPCODE.xml`) |
| `egroup_lookup_opendart` | DART key | `mode` (`company` \| `corp_code`), `corp_code` (8-digit) or `query`/`corp_name` | Opt-in OpenDART `company.json` lookup or bounded `corpCode.xml` ZIP search |

### Synthetic Output Example (`structuredContent`)

```json
{
  "operation": "appnGroupAssetsListApi",
  "reported_total_count": 1,
  "pages_fetched": 1,
  "items": [
    {
      "presentnYear": "202605",
      "unityGrupCode": "K0000001",
      "unityGrupNm": "합성예시그룹",
      "assetsTotamt": "123,450",
      "caplTotamt": "54,320"
    }
  ],
  "parsed_decimals": [
    {
      "assetsTotamt": "123450",
      "caplTotamt": "54320"
    }
  ],
  "provenance": {
    "data_id": "15091890",
    "unit_note": "10억원 (KRW billions; raw strings preserved)",
    "warnings": []
  }
}
```
*(100% synthetic example data.)*

---

## CLI Commands

All options use `--long` flags (`--all-pages` requires `--all-pages` or `--all-pages=true|false` so positional `<OPERATION>` arguments cannot be swallowed).

```bash
# 1. List all 16 operations (offline, no key required)
korea-egroup-mcp operations --format json

# 2. Discover available disclosure periods (15091910)
korea-egroup-mcp public-ym --job-se-code 0001 --presentn-year 2026 --format json

# 3. Query KFTC operations (JSON / CSV / UTF-8 BOM CSV for Excel on Windows)
korea-egroup-mcp query appnGroupAffiListApi --presentn-year 202605 --unity-grup-code K0000001 --all-pages=true --format json
korea-egroup-mcp query financeCompSttusListApi --presentn-year 202605 --unity-grup-code K0000001 --format csv --csv-bom --output finance_excel.csv
korea-egroup-mcp query holdingProgCompStusListApi --presentn-ym 202606 --check-freshness --cache-dir .egroup-cache

# 4. Offline normalized 13-digit jurirno <-> jurir_no join
korea-egroup-mcp join-dart --ftc-input ftc_affiliates.json --dart-input dart_companies.json --format json

# 5. Opt-in OpenDART lookups (requires DART_API_KEY or OPENDART_API_KEY)
korea-egroup-mcp lookup-dart company --corp-code 00000001 --format json
korea-egroup-mcp lookup-dart corp-code --query "합성예시" --format json

# 6. Start read-only stdio MCP server
korea-egroup-mcp mcp
```

---

## Supported 15 Services / 16 Operations

Base URL: `https://apis.data.go.kr/1130000` | Portal specs: `https://www.data.go.kr/data/{Data ID}/openapi.do`

| # | Data ID | Service Path | Operation Path | Required Params | Optional Params | Schedule & Notes |
|---|---|---|---|---|---|---|
| 1 | `15091910` | `publicYmList` | `publicYmListApi` | — | `jobSeCode`, `presentnYear` (`YYYY`) | Monthly; discovers `othbcYm` |
| 2 | `15091886` | `appnGroupSttusList` | `appnGroupSttusListApi` | `presentnYear` (`YYYYMM`) | — | May 1 annually |
| 3 | `15091890` | `appnGroupAssetsList` | `appnGroupAssetsListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode` | May 1; **Unit: `10억원`** |
| 4 | `15091891` | `appnGroupAffiList` | `appnGroupAffiListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode` | May 1; affiliate overview |
| 5 | `15091894` | `affiliationCompSttusList` | `affiliationCompSttusListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | May 1; affiliate status |
| 6 | `15091895` | `financeCompSttusList` | `financeCompSttusListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | May 1; financials |
| 7 | `15091898` | `executiveCompSttusList` | `executiveCompSttusListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | May 1; executives |
| 8 | `15091900` | `stockholderCompSttusList` | `stockholderCompSttusListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | May 1; shareholders |
| 9 | `15091902` | `typeOfBusinessCompSttusList` | `typeOfBusinessCompSttusListApi` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | **Cutoff `202305`** (through 2023 only) |
| 10 | `15093659` | `tyAssetsRentDelngDtlsList` | `tyAssetsRentDelngDtlsListApi` | — | `pdBeginPresentnYm`, `pdEndPresentnYm`, `unityGrupCode`, `bizrno`, `jurirno` | Monthly; **Legacy path** (affiliation changes) |
| 11 | `15093661` | `grupRotatInvstmntList` | `grupRotatInvstmntListApi` | `presentnYm` (`YYYYMM`) | — | Aug–Sep; circular shareholding |
| 12 | `15093663` | `sllInnerQotaList` | `sllInnerQotaListApi` | `presentnYm` (`YYYYMM`) | — | Aug–Sep; internal trades (**`백만원`**) |
| 13 | `15093666` | `innerQotaEqltrmCmprList` | `innerQotaEqltrmCmprUnityListApi` | `unityGrupCode` (8-char) | — | **URL Exception #2a**; **`백만원`** |
| 14 | `15093666` | `innerQotaEqltrmCmprList` | `innerQotaEqltrmCmprAssetsListApi` | `presentnYm` (`YYYYMM`) | — | **URL Exception #2b**; **`백만원`** |
| 15 | `15091905` | `holdingGenFinCompSttusList` | `holdingGenFinCompSttusListApi` | `presentnYm` (`YYYYMM`) | — | Jun & Dec; holding financials |
| 16 | `15091909` | `holdingProgCompSttusList` | `holdingProgCompStusListApi` | `presentnYm` (`YYYYMM`) | `jurirno`, `bizrno` | Jun & Dec; **URL Exception #1** (`Stus` single `t`) |

---

## FAQ

**Q1. Why are there 5 MCP tools for 16 API operations?**  
Consolidating all 16 KFTC operations behind `egroup_list_operations` + `egroup_query` keeps the MCP tool surface small and predictable for LLM agents while preserving full typed validation and provenance for every endpoint.

**Q2. Why doesn't `korea-egroup-mcp` read my `.env` file automatically?**  
By design, `korea-egroup-mcp` reads process environment variables only (`std::env::var`) so untrusted workspace `.env` files cannot silently inject or override credentials. Export variables in your shell or configure `env` / `env_vars` in your MCP client.

**Q3. Can I join FTC records directly against OpenDART `corpCode.xml`?**  
No. `corpCode.xml` does not contain 13-digit corporate registration numbers (`jurir_no`). Fetch `company.json` records first (which include `jurir_no`), then run `join-dart` / `egroup_join_dart`. Name-only auto-joining is strictly prohibited.

**Q4. Why does `typeOfBusinessCompSttusListApi` (`15091902`) return 0 rows after `202305`?**  
Per the official `data.go.kr` notice, this dataset was discontinued after 2023 (`202305`). Queries after `202305` succeed with 0 rows and record a cutoff warning in `warnings`.

**Q5. How do I prevent Hangul mojibake when opening CSV files in Excel on Windows?**  
Add `--csv-bom` alongside `--format csv` to prepend a UTF-8 BOM (`EF BB BF`). Default `--format csv`, `json`, `jsonl`, and MCP `stdout` never emit a BOM.

**Q6. Why might OpenDART fail on a custom FIPS-hardened host while KFTC works?**  
`opendart.fss.or.kr` currently negotiates only non-ECDHE TLS 1.2 cipher suites (`DHE-RSA-AES128-SHA256`, `AES128-GCM-SHA256`, etc.). If host OS policy disables all non-ECDHE TLS 1.2 suites, live OpenDART handshakes cannot complete; KFTC (`rustls`) and offline `join-dart` are unaffected.

---

## Documentation, Credits & License

- **Software License**: [MIT License](LICENSE) (separate from upstream public data terms)
- **Third-Party Notices & Credits**: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — acknowledges [`dolseom/gongsi-mcp`](https://github.com/dolseom/gongsi-mcp) and [`YoungsoonLee/korea-data-mcp`](https://github.com/YoungsoonLee/korea-data-mcp) strictly as public API coverage and README structure references (zero copied code).
- **Technical References**:
  - Official API Terms, Units & Quirks: [docs/OFFICIAL_API_TERMS.md](docs/OFFICIAL_API_TERMS.md)
  - Character Encoding, BOM & Unicode Paths: [docs/ENCODING.md](docs/ENCODING.md)
  - OS, TLS, MCP Protocol & Client Compatibility: [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md)
  - Security Policy: [SECURITY.md](SECURITY.md) · Contributing: [CONTRIBUTING.md](CONTRIBUTING.md) · Changelog: [CHANGELOG.md](CHANGELOG.md)
