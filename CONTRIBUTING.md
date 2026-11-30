# Contributing to korea-egroup-mcp

Thank you for your interest in contributing to `korea-egroup-mcp`. Please follow these project rules carefully before opening a pull request.

For documentation changes, follow the [Korean writing guide](docs/WRITING_GUIDE.md) and check that the Korean and English instructions describe the same behavior.

## Clean-Room & Independent Implementation Policy

- `korea-egroup-mcp` is an independent open-source Rust project implementing the official Korea Fair Trade Commission (KFTC) Enterprise Group Portal OpenAPI (`https://apis.data.go.kr/1130000`) and optional OpenDART (`https://opendart.fss.or.kr/api/`) specifications.
- **Do NOT copy or fork code** from `gongsi-mcp`, `korea-data-mcp`, or any external repository. External projects may be referenced solely for feature comparison, public API documentation cross-checking, and documentation layout ideas.

## Synthetic-Only Fixtures & Repository Hygiene (Strict)

Every contributor MUST keep the public repository free of sensitive or non-public material:
- **Use synthetic fixtures ONLY** in `tests/fixtures/` and all automated tests.
- Preserve `.gitattributes` rules so binary and EUC-KR/CP949 byte-exact fixtures under `tests/fixtures/` are never corrupted by line-ending conversions.
- **NEVER commit**:
  - Real or test-account API keys (`EGROUP_API_KEY`, `DATA_GO_KR_API_KEY`, `DART_API_KEY`, `OPENDART_API_KEY`)
  - Real fetched API responses from `apis.data.go.kr` or `opendart.fss.or.kr`
  - Private corporate research data, host paths, or personally identifiable information (PII)
  - Local cache directories (`raw/`, `derived/`, `.egroup-cache/`, `.korea-egroup-cache/`, `cache/`), `manifest.jsonl`, databases (`*.db`, `*.sqlite*`, `*.duckdb`), or log files (`*.log`)
- Live API smoke tests live strictly in `tests/live_smoke.rs` marked with `#[ignore]`. Never un-ignore live API tests or add secrets to CI workflows.

## Architecture & Security Invariants

Pull requests must preserve all existing safety guarantees:
1. `#![forbid(unsafe_code)]` across the crate.
2. Stable MCP tool names (`egroup_list_operations`, `egroup_get_public_ym`, `egroup_query`, `egroup_join_dart`, `egroup_lookup_opendart`) and environment variable names (`EGROUP_API_KEY`, `DATA_GO_KR_API_KEY`, `DART_API_KEY`, `OPENDART_API_KEY`, `EGROUP_CACHE_DIR`).
3. Environment-variable-only API keys (`SecretString` with zeroization and `redact_secrets`, never CLI flags or MCP tool parameters).
4. Strict HTTPS host allowlist (`apis.data.go.kr`, `opendart.fss.or.kr`), TLS >= 1.2 verification (`rustls` + `ring` + `rustls-platform-verifier` for KFTC; scoped OS/platform `native-tls` for OpenDART), `Policy::none()` redirect blocking, and sanitized transport errors with URL/secret stripping.
5. `test-loopback` overrides strictly gated behind `#[cfg(feature = "test-loopback")]`.
6. `validate_safe_path` workspace-boundary checks on all local file/cache inputs and outputs (including Unicode paths).
7. Lossless raw string preservation for all monetary values and corporate/group identifiers (`jurirno`, `bizrno`, `unityGrupCode`, `corp_code`, `stock_code`).
8. Strict normalized 13-digit `jurirno` ↔ `jurir_no` DART join semantics — never assume `corpCode.xml` contains `jurir_no` and never auto-join by corporate name.
9. MCP `stdout` reserved strictly for UTF-8 (no BOM) JSON-RPC 2.0 frames; all logging directed to `stderr`.

## Local Development & Verification

Ensure Rust `1.88+` (MSRV) or current `stable` with `rustfmt` and `clippy` is installed (on Linux, also install `pkg-config` and `libssl-dev` / `openssl-devel`), then run all checks before submitting a PR:

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --all-features
cargo deny --all-features --locked check licenses sources advisories
```

Verify `git status --short --untracked-files=all` contains no caches, databases, logs, `.env*` files (other than `.env.example`), or real API outputs.

## Publishing a Cargo Release

Run **Publish Cargo package and MCP Registry** from the Actions tab. Choose the mode in the run form:

- `validate` checks package identity and runs `cargo publish --locked --dry-run` on the selected branch.
- `verify-oidc` runs on `main` and checks that crates.io issues the workflow a short-lived token.
- `publish` runs on `main` and uploads a new Cargo version, then registers it with the MCP Registry.

The `crates-io` environment allows `main` and requires a reviewer configured in its GitHub deployment
protection rules to approve the OIDC job. The trusted publisher on crates.io must match the GitHub
owner `kyu7002`, repository `korea-egroup-mcp`, workflow filename `publish-cargo.yml`, and environment
`crates-io`.

If authentication fails, confirm those four fields and the deployment approval, then rerun `verify-oidc`.
If crates.io already lists the intended new version and Registry publishing failed, confirm that the
published crate is the expected version and run **Publish to MCP Registry** from `main`.
After the first successful OIDC publication, revoke the old crates.io token and remove the legacy
GitHub Actions `CARGO_REGISTRY_TOKEN` secret.
