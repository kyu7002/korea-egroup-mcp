# korea-egroup-mcp

[한국어](README.md) · **English**

[![CI on main](https://github.com/kyu7002/korea-egroup-mcp/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kyu7002/korea-egroup-mcp/actions/workflows/ci.yml?query=branch%3Amain)
[![crates.io](https://img.shields.io/crates/v/korea-egroup-mcp)](https://crates.io/api/v1/crates/korea-egroup-mcp)
[![MIT License](https://img.shields.io/github/license/kyu7002/korea-egroup-mcp)](LICENSE)

A Rust CLI and local MCP server for public enterprise group disclosures from the Korea Fair Trade Commission (KFTC). It queries 16 operations across 15 KFTC services and joins KFTC records with Financial Supervisory Service OpenDART company profiles by corporate registration number. This independent implementation uses official API specifications. It has no affiliation with the KFTC, the Public Data Portal, or the Financial Supervisory Service.

Official MCP Registry identifier [`mcp-name: io.github.kyu7002/korea-egroup-mcp`](https://registry.modelcontextprotocol.io/v0.1/servers/io.github.kyu7002%2Fkorea-egroup-mcp/versions/0.1.0)

[Quick start](#quick-start) · [MCP tools](#mcp-tools) · [CLI examples](#cli-examples) · [Troubleshooting](#troubleshooting)

## Quick start

With Cargo installed, install the CLI and list its operations without an API key.

```bash
cargo install korea-egroup-mcp --version 0.1.0 --locked
korea-egroup-mcp --version
korea-egroup-mcp operations --format json
```

The [installation guide](docs/INSTALL.en.md) covers downloads for Windows, macOS, and Linux, SHA-256 checks, source builds, API keys, and setup for Antigravity, Codex, and Claude Code. The [v0.1.0 release](https://github.com/kyu7002/korea-egroup-mcp/releases/tag/v0.1.0) contains x64 and ARM64 archives for all three operating systems. Live KFTC calls require a Public Data Portal key and approval for the requested dataset. Live OpenDART calls require a separate key.

## MCP tools

The client starts `korea-egroup-mcp mcp` as a local process. The server exchanges UTF-8 JSON-RPC messages over stdio and sends diagnostics to stderr. Use `egroup_list_operations` to inspect validated inputs and units, then select an operation with `egroup_query`.

| MCP tool | Required key | Main inputs and purpose |
| --- | --- | --- |
| `egroup_list_operations` | None | Inspect operations, inputs, and units with optional `filter`. |
| `egroup_get_public_ym` | KFTC | Discover disclosure periods (`othbcYm`) using `job_se_code` (`0001` or `0003`), `presentn_year` (`YYYY`), or `check_ym` (`YYYYMM`). |
| `egroup_query` | KFTC | Select an API `operation`. Supply fields such as `presentn_year`, `presentn_ym`, `unity_grup_code`, `jurirno`, or `bizrno` as the operation requires. Supports `fetch_all` and `check_freshness`. |
| `egroup_join_dart` | None | Join by corporate registration number. Provide one of `ftc_path` or `ftc_records` and one of `dart_path` or `dart_companies`. |
| `egroup_lookup_opendart` | OpenDART | With `mode: "company"`, provide an eight-digit `corp_code`. With `mode: "corp_code"`, optionally filter with `query` or `corp_name`. |

The tools advertise read-only behavior and perform no writes to upstream APIs. Offline joins read local files, and optional disk caching is scoped to the server's working directory. See the [API and operation reference](docs/OFFICIAL_API_TERMS.md) for operation-specific requirements.

## CLI examples

Company names and identifiers below are synthetic. For live queries, supply a published disclosure period and an actual identifier. `public-ym` takes a `YYYY` year. Individual queries use `YYYYMM` with `--presentn-year` or `--presentn-ym` as specified by the operation. Pass `--all-pages` or `--all-pages=true` for pagination.

```bash
korea-egroup-mcp public-ym --job-se-code 0001 --presentn-year 2026 --format json
korea-egroup-mcp query appnGroupAffiListApi --presentn-year 202605 --unity-grup-code K0000001 --all-pages=true --format json
korea-egroup-mcp query financeCompSttusListApi --presentn-year 202605 --unity-grup-code K0000001 --format csv --csv-bom --output finance_excel.csv
korea-egroup-mcp query holdingProgCompStusListApi --presentn-ym 202606 --check-freshness --cache-dir .egroup-cache
korea-egroup-mcp join-dart --ftc-input ftc_affiliates.json --dart-input dart_companies.json --format json
korea-egroup-mcp lookup-dart company --corp-code 00000001 --format json
korea-egroup-mcp lookup-dart corp-code --query "Example Company" --format json
```

An offline join needs OpenDART `company.json` profile records containing `jurir_no`. The OpenDART `corpCode.xml` archive supports corporate-code lookup and omits `jurir_no`. The join uses only normalized 13-digit `jurirno` and `jurir_no` values and never infers matches by name. Results distinguish `MatchedExact`, `MatchedRenamed`, `AmbiguousDuplicate`, and `Unmatched`.

## Architecture

```mermaid
flowchart TB
    Client["MCP client"] -->|stdio JSON-RPC| Server["Five MCP tools"]
    Terminal["Terminal"] --> CLI["CLI"]
    Server --> Core["Shared core: validation, XML, pagination"]
    CLI --> Core
    Core -->|rustls| FTC["KFTC Enterprise Group OpenAPI"]
    Core -->|native-tls, optional| DART["FSS OpenDART"]
    Core <-->|Optional cache or offline join| Files["Files in the working directory"]
```

The shared core validates operation inputs and pagination budgets. Its XML decoder checks for conflicts among the BOM, XML declaration, and HTTP `charset`. Results preserve raw monetary and identifier strings and record the response SHA-256 and other source metadata in `provenance`. [Encoding and output](docs/ENCODING.md) · [Platform, TLS, and protocol verification](docs/COMPATIBILITY.md)

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| The executable cannot be found. | Check the OS and architecture, then use the executable's absolute path in your MCP client. See the [installation guide](docs/INSTALL.en.md). |
| The server ignores my `.env` file. | The server reads its process environment. Set variables in the launching shell or configure the client to pass them to the server. Check dataset approval for live KFTC requests. |
| Recent industry data (`15091902`) is empty. | `typeOfBusinessCompSttusListApi` stops at `202305`. For other operations, inspect `warnings` and `provenance` for the requested period and pagination limits. |
| Korean text is garbled in Excel on Windows. | Use `--format csv --csv-bom` to generate UTF-8 CSV with a BOM. |
| Only OpenDART reports a TLS error. | Check whether platform TLS policy permits the TLS 1.2 suites OpenDART has used. Keep certificate verification and system policy enabled. Use an offline join if you already have company profile records. [TLS compatibility](docs/COMPATIBILITY.md) |

## Usage terms and reporting

The code is distributed under the [MIT License](LICENSE). Use and redistribution of retrieved data follow the [source providers' terms and dataset conditions](docs/OFFICIAL_API_TERMS.md). Use synthetic examples in public issues and keep API keys and live responses out of them. For vulnerability reports, follow the private reporting instructions in the [security policy](SECURITY.md).

[Contributing](CONTRIBUTING.md) · [Writing guide (Korean)](docs/WRITING_GUIDE.md) · [Changelog](CHANGELOG.md) · [Third-party notices and credits](THIRD_PARTY_NOTICES.md)
