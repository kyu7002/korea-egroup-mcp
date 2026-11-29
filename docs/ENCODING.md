# Character Encoding, Output Purity & Unicode Path Reference (`ENCODING`)

`korea-egroup-mcp` processes Korean corporate disclosure XML/JSON feeds across heterogeneous legacy encodings (`UTF-8`, `EUC-KR`, `CP949`) while enforcing strict UTF-8 output invariants on CLI and MCP stdio streams.

---

## 1. Unified Strict XML Decoding (`decode_xml_bytes_strict`)

All XML ingestion paths — KFTC HTTP responses (`src/xml.rs`), local CLI/MCP FTC input files (`src/cli.rs`), local DART XML checks (`src/dart.rs`), and OpenDART `corpCode.xml` / XML error payloads (`src/opendart.rs`) — share a single canonical decoder: `korea_egroup_mcp::xml::decode_xml_bytes_strict`.

### 1.1 Explicit Signal Priority & Contradiction Rejection

`decode_xml_bytes_strict(raw_bytes, content_type, secrets)` inspects three explicit metadata sources:
1. **Byte Order Mark (BOM)**: `EF BB BF` (`UTF-8`), `FF FE` (`UTF-16LE`), `FE FF` (`UTF-16BE`), or 4-byte `UTF-32` BOMs.
2. **XML Declaration (`<?xml ... encoding="..."?>`)**: Parsed strictly from true XML declarations in the prologue; non-declaration processing instructions such as `<?xml-stylesheet ...?>` are ignored.
3. **HTTP `Content-Type` `charset=` parameter**: Extracted when reading HTTP responses (`None` for local files).

| Input Condition | Behavior | Rationale |
|---|---|---|
| No BOM, no XML `encoding`, no HTTP `charset` | Decodes strictly as **UTF-8** (`std::str::from_utf8`); non-UTF-8 bytes fail with `EgroupError::XmlParse` | XML 1.0 §4.3.3 default; prevents silent heuristic CP949 guessing |
| Valid BOM + matching (or absent) XML `encoding` & HTTP `charset` | Strips BOM and decodes with the agreed encoding | Standard BOM-tagged `UTF-8`, `UTF-16LE`, or `UTF-16BE` |
| **Contradiction** between BOM and XML `encoding` (e.g. `UTF-8` BOM + `encoding="EUC-KR"`) | **Rejected** (`EgroupError::XmlParse`) | Prevents 3-byte UTF-8 Hangul sequences from being silently misdecoded into 2-byte CP949 mojibake |
| **Contradiction** between HTTP `charset` and XML `encoding` (e.g. `charset=UTF-8` + `encoding="EUC-KR"`) | **Rejected** (`EgroupError::XmlParse`) | Eliminates ambiguous server header vs. payload metadata |
| `UTF-16` / `UTF-16LE` / `UTF-16BE` **without** BOM | **Rejected** (`EgroupError::XmlParse`) | XML 1.0 §4.3.3 requires a BOM for UTF-16 entities |
| `UTF-32` BOM or `UTF-32*` label | **Rejected** (`EgroupError::XmlParse`) | Out-of-scope 4-byte encoding |
| Empty, unquoted, or unknown `encoding="..."` / `charset=...` | **Rejected** (`EgroupError::XmlParse`) | Never falls back silently to UTF-8 or Latin-1 |
| Truncated multi-byte sequence or unmapped byte in any encoding | **Rejected** (`EgroupError::XmlParse`) | Uses `decode_without_bom_handling` and fails if `had_errors == true` (`U+FFFD` replacement is never silently accepted) |

### 1.2 Supported Korean Legacy Encoding Labels

WHATWG `encoding_rs::Encoding::for_label` natively resolves `euc-kr`, `csEUCKR`, `korean`, `ks_c_5601-1987`, `ks_c_5601-1989`, `ksc5601`, `ksc_5601`, `iso-ir-149`, and `windows-949`, **but does not resolve `"CP949"`, `"MS949"`, `"x-windows-949"`, or `"uhc"`**.

`korea-egroup-mcp` explicitly maps all of the following case-insensitive labels to the unified Korean `EUC_KR` (Unified Hangul Code / CP949 superset) decoder in `encoding_rs`:
- `EUC-KR` / `CSEUCKR` / `KOREAN`
- `CP949` / `MS949` / `WINDOWS-949` / `X-WINDOWS-949` / `UHC`
- `KS_C_5601-1987` / `KS_C_5601-1989` / `KSC5601` / `KSC_5601` / `ISO-IR-149`

This preserves precomposed Syllables (`가`–`힣`, including complex final consonants / 겹받침 such as `갋`, `삶`, `읊`), Extended Hangul (확장 완성형 CP949), Hanja (한자), and Japanese Kana/Kanji appearing in corporate and shareholder disclosures.

### 1.3 Raw Byte Hash Preservation

Provenance SHA-256 digests (`Provenance::raw_sha256s`, `PageProvenance::raw_sha256`, and `manifest.jsonl`) are always computed over the **undecoded original wire bytes** before character decoding, ensuring reproducible cryptographic verification regardless of source encoding.

---

## 2. Output Encoding & Excel CSV BOM Policy

| Surface | Encoding | BOM Policy |
|---|---|---|
| MCP `stdout` (`korea-egroup-mcp mcp`) | Newline-delimited UTF-8 JSON-RPC 2.0 | **Never** emits BOM (`EF BB BF`) |
| CLI `--format json` | UTF-8 JSON (RFC 8259 §8.1) | **Never** emits BOM (`--csv-bom` rejected pre-flight) |
| CLI `--format jsonl` | UTF-8 JSON Lines | **Never** emits BOM (`--csv-bom` rejected pre-flight) |
| CLI `--format csv` *(default)* | UTF-8 RFC 4180 CSV | **No BOM** by default (POSIX / pandas / DuckDB / Polars clean) |
| CLI `--format csv --csv-bom` *(opt-in)* | UTF-8 RFC 4180 CSV | **Prepends `EF BB BF`** so Microsoft Excel on Windows opens Korean Hangul columns without mojibake |

All CSV outputs apply per-cell `redact_secrets` **before** `sanitize_csv_cell` formula-injection neutralization (`'=` / `'+` / `'@` / control characters / non-numeric leading `-`) and RFC 4180 quoting.

---

## 3. Unicode Workspace Paths & Repository Line Endings

- **Unicode File & Directory Paths**: `validate_safe_path` (`src/security.rs`) supports Korean Hangul (including 겹받침), Hanja, Japanese, spaces, and parentheses in relative workspace paths (`--output`, `--ftc-input`, `--dart-input`, `--cache-dir`, `EGROUP_CACHE_DIR`, and MCP `ftc_path` / `dart_path` / `cache_dir`) while blocking `..` traversal, symlinks escaping `current_dir()`, UNC/device prefixes, and Windows Alternate Data Streams (`:`).
- **Repository `.gitattributes` & `.editorconfig`**: Source and documentation files are normalized to UTF-8 with `LF` line endings across OSes, while binary archives (`*.zip`, `*.bin`) and non-UTF-8 synthetic test fixtures (`tests/fixtures/e2e/ftc/edge/euc_kr_*.xml`) are marked `binary` so Git never alters their raw byte sequences.
