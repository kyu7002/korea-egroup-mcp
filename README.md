# korea-egroup-mcp

MCP Registry name: `mcp-name: io.github.kyu7002/korea-egroup-mcp`

**언어 / Language**: **한국어** | [English (README.en.md)](README.en.md)

`MIT License` · `Rust 1.88+ (Edition 2024)` · `MCP 2025-11-25 & 2026-07-28` · `#![forbid(unsafe_code)]`

**대한민국 공정거래위원회 기업집단포털** 공개 REST/XML OpenAPI (`https://apis.data.go.kr/1130000`) **15개 서비스 · 16개 오퍼레이션 전수**와 **금융감독원 DART 법인등록번호(`jurirno` ↔ `jurir_no`) 정규화 조인** 및 선택적 **OpenDART 조회**를 지원하는 독립 오픈소스 Rust CLI 겸 읽기 전용 stdio MCP 서버입니다.

> [!IMPORTANT]
> **비공식 독립 프로젝트 안내**: `korea-egroup-mcp`는 공공데이터포털(`data.go.kr`), 공정거래위원회 `.docx`·Swagger 명세, 금융감독원 OpenDART 공식 문서를 바탕으로 처음부터 독립 구현(clean-room)한 **비공식 오픈소스 소프트웨어**입니다. 공정거래위원회, 행정안전부 공공데이터포털, 금융감독원과 어떠한 제휴·보증·공식 인증 관계도 없습니다. 소프트웨어 코드는 [MIT 라이선스](LICENSE)로 배포되며, 조회되는 공공데이터의 이용조건은 각 원천 기관 약관([docs/OFFICIAL_API_TERMS.md](docs/OFFICIAL_API_TERMS.md))을 따릅니다.

---

## 핵심 기능 요약

- **공정위 기업집단 15개 서비스 · 16개 오퍼레이션 전수 지원**: 지정집단 현황·자산·계열사·재무·임원·주주·계열변동·순환출자·내부거래·지주회사 등 16개 오퍼레이션 정적 레지스트리, 날짜·식별자 사전 검증 및 공식 URL 예외 2건(`holdingProgCompStusListApi`, `innerQotaEqltrmCmpr*`) 내장.
- **5개 MCP 도구 vs. 16개 API 오퍼레이션 분리 설계**: 16개 오퍼레이션을 개별 도구로 난립시키지 않고, **5개의 읽기 전용 MCP 도구**(`egroup_list_operations`, `egroup_get_public_ym`, `egroup_query`, `egroup_join_dart`, `egroup_lookup_opendart`)로 통합해 LLM 컨텍스트 비용을 최소화합니다.
- **엄격한 단일 XML 디코딩 & 원문 보존**: `UTF-8`, BOM 포함 `UTF-16LE`/`BE`, `EUC-KR`/`CP949`/`MS949` 명세 기반 단일 디코더(`decode_xml_bytes_strict` — BOM·선언·HTTP `charset` 충돌 및 추측성 디코딩 차단), 모든 금액·식별자 원문 문자열 100% 보존, SHA-256 출처(`provenance`) 기록, 기본 UTF-8(BOM 없음) 출력 및 Excel용 `--csv-bom` 옵션 지원 ([docs/ENCODING.md](docs/ENCODING.md)).
- **엄격한 13자리 DART 법인등록번호 조인**: 공정위 `jurirno`와 OpenDART `company.json`의 `jurir_no`를 정규화 13자리 숫자로만 조인하며(`MatchedExact`, `MatchedRenamed`, `AmbiguousDuplicate`, `Unmatched`), **동명 법인 자동 조인을 절대 수행하지 않습니다**.
- **이중 TLS 1.2+ 격리 전송 & 보안 설계**: 공정위(`apis.data.go.kr`)는 순수 Rust `rustls`(`ring` + `rustls-platform-verifier`), OpenDART(`opendart.fss.or.kr`)는 비-ECDHE TLS 1.2 암호 스위트 호환을 위해 격리된 플랫폼 `native-tls`를 사용하며, 인증서·호스트명 검증, 리다이렉트 차단(`Policy::none()`), 환경변수 전용 키 로드(`SecretString` zeroize + `redact_secrets`), 경로 경계 검증(`validate_safe_path`), 강화된 ZIP 헤더/EOCD 검증(`zip 9.7.3`)을 적용합니다.

---

## 아키텍처 개요

```mermaid
flowchart LR
  Client["MCP 클라이언트 (AGY / Codex / Claude)"] -- "stdio JSON-RPC 2.0 (UTF-8)" --> MCP["korea-egroup-mcp (5 Read-Only Tools)"]
  CLI["터미널 사용자"] -- "CLI Subcommands" --> Core["공용 코어 (16-Op 레지스트리 · 엄격 XML · 예산 · 마스킹)"]
  MCP --> Core
  Core -- "HTTPS TLS 1.2+ (rustls)" --> FTC["공정위 기업집단 OpenAPI (apis.data.go.kr)"]
  Core -- "HTTPS TLS 1.2+ (native-tls, 선택)" --> DART["금융감독원 OpenDART (opendart.fss.or.kr)"]
  Core -. "선택적 로컬 캐시 / 오프라인 조인" .-> FS["작업공간 내부 파일 (raw / derived / JSON / CSV)"]
```

### 5개 MCP 도구와 16개 공정위 API 오퍼레이션의 관계

| 구분 | 개수 | 역할 |
|---|---|---|
| **MCP 도구 (`egroup_*`)** | **5개** | 에이전트가 호출하는 인터페이스 (`egroup_list_operations`, `egroup_get_public_ym`, `egroup_query`, `egroup_join_dart`, `egroup_lookup_opendart`) |
| **공정위 OpenAPI 오퍼레이션** | **16개** (15개 서비스) | `egroup_query`의 `operation` 인자(또는 CLI `query <OPERATION>`)로 선택해 호출하는 실제 공공데이터포털 엔드포인트 |

---

## 빠른 시작 및 OS별 설치

### 1. 운영체제별 요구 사양 (MSRV: Rust `1.88+`, Edition `2024`)

- **Windows (`x86_64` / `ARM64`) & macOS (`Apple Silicon` / `Intel`)**: 공정위는 `rustls`, OpenDART는 OS 내장 TLS(Windows `Schannel`, macOS `Security.framework`)를 사용하므로 별도 OpenSSL·`perl`·`nasm` 설치 없이 즉시 빌드됩니다.
- **Linux (`x86_64` / `ARM64`)**: OpenDART `native-tls`가 시스템 OpenSSL을 동적 링크하므로 빌드 시 `pkg-config`와 OpenSSL 개발 헤더, 런타임에 `ca-certificates`가 필요합니다.
  ```bash
  # Debian / Ubuntu
  sudo apt-get update && sudo apt-get install -y pkg-config libssl-dev ca-certificates

  # Fedora / RHEL
  sudo dnf install -y pkgconf-pkg-config openssl-devel ca-certificates
  ```

### 2. 소스 빌드 및 로컬 설치

```bash
# 로컬 소스에서 릴리스 바이너리 빌드 (출력: target/release/korea-egroup-mcp[.exe])
cargo build --release --locked

# 또는 Cargo bin 디렉터리(~/.cargo/bin)에 설치
cargo install --path . --locked

# 오프라인 동작 확인 (API 키 불필요)
korea-egroup-mcp --version
korea-egroup-mcp operations --format json
```

### 3. 패키지 및 사전 빌드 바이너리

[crates.io](https://crates.io/crates/korea-egroup-mcp)에서 게시된 버전을 확인한 후 설치할 수 있습니다. Linux에서는 앞의 OpenSSL 빌드 요구 사양을 먼저 충족해야 합니다.

```bash
cargo install korea-egroup-mcp --version 0.1.0 --locked
```

Rust 컴파일러 없이 설치하려면 [GitHub Releases](https://github.com/kyu7002/korea-egroup-mcp/releases)에 게시된 운영체제·아키텍처별 압축파일을 내려받아 `SHA256SUMS.txt`로 검증한 후 실행파일을 PATH에 등록하세요. 릴리스 파일이 아직 생성되지 않았다면 소스 빌드 방법을 이용하세요.

MCP Registry 식별자: `io.github.kyu7002/korea-egroup-mcp`. 실제 게시 상태는 [공식 Registry](https://registry.modelcontextprotocol.io/)와 위 패키지 페이지에서 확인할 수 있습니다. Homebrew와 winget 패키지는 제공하지 않습니다.

### 4. API 인증키 발급 및 환경변수 설정

API 키는 **프로세스 환경변수로만** 읽습니다. CLI 플래그나 MCP 도구 인자로 키를 받지 않으며, **디스크의 `.env` 파일을 자동으로 읽지 않습니다** ([`.env.example`](.env.example) 참고).

| 환경변수 | 용도 | 필수 여부 |
|---|---|---|
| `EGROUP_API_KEY` | 공공데이터포털(`data.go.kr`) 공정위 기업집단 OpenAPI 인증키 (기본) | 실시간 공정위 조회 시 필수 |
| `DATA_GO_KR_API_KEY` | 공정위 OpenAPI 인증키 대체 환경변수 | `EGROUP_API_KEY` 미설정 시 폴백 |
| `DART_API_KEY` | 금융감독원 OpenDART `crtfc_key` (기본) | 선택 (`lookup-dart` / `egroup_lookup_opendart` 전용) |
| `OPENDART_API_KEY` | OpenDART 인증키 대체 환경변수 | `DART_API_KEY` 미설정 시 폴백 |
| `EGROUP_CACHE_DIR` | 작업공간 내부 상대경로 디스크 캐시 디렉터리 | 선택 (기본값: 디스크 미저장) |

```powershell
# Windows PowerShell (현재 세션)
$env:EGROUP_API_KEY = "발급받은_공공데이터포털_인증키"
$env:DART_API_KEY = "발급받은_오픈다트_인증키"   # 선택
```

```bash
# Linux / macOS (bash / zsh)
export EGROUP_API_KEY="발급받은_공공데이터포털_인증키"
export DART_API_KEY="발급받은_오픈다트_인증키"   # 선택
```

> **Decoding / Encoding 키 자동 처리**: 공공데이터포털의 일반 Decoding 키와 퍼센트 인코딩된 Encoding 키 모두 그대로 설정할 수 있습니다(`is_pre_percent_encoded`로 이중 인코딩 방지).

---

## MCP 클라이언트 연결 설정

### 1. Google Antigravity (AGY) — *CLI 문법 및 설정 스키마 검증 완료* ([공식 문서](https://antigravity.google/docs/mcp))

`<workspace>/.agents/mcp_config.json` 또는 `~/.gemini/config/mcp_config.json`에 등록합니다(`cwd`는 파일 입출력 경계의 기준이 되는 작업 디렉터리):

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

또는 AGY CLI(`agy mcp add` — 옵션 플래그는 `<name>` 앞에 위치):

```bash
agy mcp add --env EGROUP_API_KEY=your-data-go-kr-key korea-egroup-mcp korea-egroup-mcp mcp
```

*(Windows에서 `PATH`에 등록하지 않은 경우 `"command": "C:\\path\\to\\korea-egroup-mcp.exe"`와 같이 절대경로를 지정하세요.)*

### 2. OpenAI Codex CLI — *문서·프로토콜 규격 기준 안내 (실클라이언트 미실행)* ([공식 문서](https://developers.openai.com/codex/mcp))

`~/.codex/config.toml` 또는 프로젝트 `.codex/config.toml`에서 `env_vars`로 호스트 셸 환경변수를 안전하게 전달합니다:

```toml
[mcp_servers.korea_egroup_mcp]
command = "korea-egroup-mcp"
args = ["mcp"]
cwd = "/path/to/your/workspace"
env_vars = ["EGROUP_API_KEY", "DATA_GO_KR_API_KEY", "DART_API_KEY", "OPENDART_API_KEY"]
startup_timeout_sec = 15
tool_timeout_sec = 60
```

### 3. Anthropic Claude Code / Claude Desktop — *문서·프로토콜 규격 기준 안내 (실클라이언트 미실행)* ([공식 문서](https://code.claude.com/docs/en/mcp))

```bash
claude mcp add --transport stdio --env EGROUP_API_KEY=your-data-go-kr-key korea-egroup-mcp -- korea-egroup-mcp mcp
```

프로젝트 `.mcp.json` 예시 (환경변수 치환 사용, 평문 키 커밋 금지):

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

## 호환성 및 검증 요약

상세 내용은 [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md)에 기록되어 있습니다.

| 영역 | 지원 범위 | 현재 검증 상태 |
|---|---|---|
| **MCP 프로토콜** | 레거시 `2025-11-25`(이하 `initialize`) 및 최신 `2026-07-28`(`server/discover` + 요청별 `_meta`) | **실행 검증 완료** (합성 E2E + Windows x64 실인증 읽기 전용 스모크 통과) |
| **로컬 빌드·테스트 (Windows x64)** | Rust `stable` 및 MSRV `1.88.0`, 공정위 `rustls` + OpenDART `Schannel` | **실행 검증 완료** (`fmt`, `clippy -D warnings`, `cargo test`, `cargo-deny`, LSP 진단) |
| **멀티 OS CI (Linux / macOS / Windows)** | GitHub Actions `stable` + MSRV `1.88` + 6개 타깃 릴리스 패키징 | **워크플로 구성 완료 (원격 저장소 CI 실행 대기 / Pending)** |
| **MCP 클라이언트** | AGY(`agy 1.5.20` 문법 대조 완료), Codex CLI, Claude Code | Codex · Claude는 **문서/프로토콜 대조 전용 (실클라이언트 미검증)** |

---

## 5개 읽기 전용 MCP 도구 및 합성 예시

모든 도구는 `readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true`를 선언하며, 미정의 인자나 인증키 이름 인자(`serviceKey`, `api_key`, `crtfc_key` 등) 전달 시 비밀값을 노출하지 않고 즉시 `invalid_input`으로 거부합니다.

| 도구명 | 키 필요 | 주요 인자 (`snake_case` 및 `camelCase` 별칭 지원) | 설명 |
|---|---|---|---|
| `egroup_list_operations` | 불필요 | `filter` | 15개 서비스·16개 오퍼레이션의 파라미터 규칙, 단위, 주의사항 조회 |
| `egroup_get_public_ym` | 공정위 키 | `job_se_code`(`0001`/`0003`), `presentn_year`(`YYYY`), `check_ym`(`YYYYMM`) | 조회 가능한 최신 공개년월(`othbcYm`) 목록 확인 |
| `egroup_query` | 공정위 키 | `operation`, `presentn_year`/`presentn_ym`, `unity_grup_code`, `jurirno`, `bizrno`, `fetch_all`, `check_freshness` | 16개 공정위 오퍼레이션 조회 (원문 문자열 보존 + `provenance`) |
| `egroup_join_dart` | 불필요 | `ftc_path` XOR `ftc_records`, `dart_path` XOR `dart_companies` | 정규화 13자리 `jurirno` ↔ `jurir_no` 오프라인 조인 (`CORPCODE.xml` 거부) |
| `egroup_lookup_opendart` | DART 키 | `mode`(`company` \| `corp_code`), `corp_code`(8자리) 또는 `query`/`corp_name` | 선택적 OpenDART 기업개황(`company.json`) 및 고유번호(`corpCode.xml` ZIP) 조회 |

### 대표 질의 예시 및 합성(Synthetic) 응답 샘플

- *"2026년 지정집단(`0001`) 공개년월을 먼저 확인하고, 가상집단 `K0000001`의 소속회사 재무현황(`financeCompSttusListApi`)을 조회해 줘."*
- *"로컬 `ftc_affiliates.json`과 DART `companies.json`을 13자리 법인등록번호로 정확히 매칭해서 상호 변경이나 미매칭 건이 있는지 보여 줘."*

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
*(위 JSON은 구조 설명을 위한 100% 가상 합성 데이터입니다.)*

---

## CLI 주요 명령어

모든 옵션은 `--long` 플래그를 사용합니다(`--all-pages`는 위치 인자 보호를 위해 `--all-pages` 또는 `--all-pages=true|false` 형식으로 지정).

```bash
# 1. 16개 오퍼레이션 명세 확인 (오프라인, 키 불필요)
korea-egroup-mcp operations --format json

# 2. 공개년월 조회 (15091910)
korea-egroup-mcp public-ym --job-se-code 0001 --presentn-year 2026 --format json

# 3. 공정위 오퍼레이션 조회 (JSON / CSV / Windows Excel용 UTF-8 BOM CSV)
korea-egroup-mcp query appnGroupAffiListApi --presentn-year 202605 --unity-grup-code K0000001 --all-pages=true --format json
korea-egroup-mcp query financeCompSttusListApi --presentn-year 202605 --unity-grup-code K0000001 --format csv --csv-bom --output finance_excel.csv
korea-egroup-mcp query holdingProgCompStusListApi --presentn-ym 202606 --check-freshness --cache-dir .egroup-cache

# 4. 오프라인 13자리 법인등록번호(jurirno <-> jurir_no) 정규화 조인
korea-egroup-mcp join-dart --ftc-input ftc_affiliates.json --dart-input dart_companies.json --format json

# 5. 선택적 OpenDART 조회 (DART_API_KEY 또는 OPENDART_API_KEY 필요)
korea-egroup-mcp lookup-dart company --corp-code 00000001 --format json
korea-egroup-mcp lookup-dart corp-code --query "합성예시" --format json

# 6. 읽기 전용 stdio MCP 서버 실행
korea-egroup-mcp mcp
```

---

## 지원 15개 서비스 · 16개 오퍼레이션 일람

공식 Base URL: `https://apis.data.go.kr/1130000` | 데이터셋 상세: `https://www.data.go.kr/data/{Data ID}/openapi.do`

| # | Data ID | Service Path | Operation Path | 필수 파라미터 | 선택 파라미터 | 기준·특이사항 |
|---|---|---|---|---|---|---|
| 1 | `15091910` | `publicYmList` | `publicYmListApi` | — | `jobSeCode`, `presentnYear`(`YYYY`) | 월 1회; 공개년월(`othbcYm`) 조회 |
| 2 | `15091886` | `appnGroupSttusList` | `appnGroupSttusListApi` | `presentnYear`(`YYYYMM`) | — | 매년 5월 1일 기준 |
| 3 | `15091890` | `appnGroupAssetsList` | `appnGroupAssetsListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode` | 5월 1일 기준; **단위: `10억원`** |
| 4 | `15091891` | `appnGroupAffiList` | `appnGroupAffiListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode` | 5월 1일 기준; 소속회사 개요 |
| 5 | `15091894` | `affiliationCompSttusList` | `affiliationCompSttusListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | 5월 1일 기준; 소속회사 현황 |
| 6 | `15091895` | `financeCompSttusList` | `financeCompSttusListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | 5월 1일 기준; 재무현황(통상 백만원) |
| 7 | `15091898` | `executiveCompSttusList` | `executiveCompSttusListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | 5월 1일 기준; 임원현황 |
| 8 | `15091900` | `stockholderCompSttusList` | `stockholderCompSttusListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | 5월 1일 기준; 주주현황 |
| 9 | `15091902` | `typeOfBusinessCompSttusList` | `typeOfBusinessCompSttusListApi` | `presentnYear`(`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | **202305 컷오프** (2023년까지만 제공) |
| 10 | `15093659` | `tyAssetsRentDelngDtlsList` | `tyAssetsRentDelngDtlsListApi` | — | `pdBeginPresentnYm`, `pdEndPresentnYm`, `unityGrupCode`, `bizrno`, `jurirno` | 매월 초; **레거시 경로명**(실제 계열변동 내역) |
| 11 | `15093661` | `grupRotatInvstmntList` | `grupRotatInvstmntListApi` | `presentnYm`(`YYYYMM`) | — | 매년 8~9월 기준; 순환출자 |
| 12 | `15093663` | `sllInnerQotaList` | `sllInnerQotaListApi` | `presentnYm`(`YYYYMM`) | — | 8~9월 기준; 내부거래 (**단위: `백만원`**) |
| 13 | `15093666` | `innerQotaEqltrmCmprList` | `innerQotaEqltrmCmprUnityListApi` | `unityGrupCode`(8자리) | — | **URL 예외 #2a**; **단위: `백만원`** |
| 14 | `15093666` | `innerQotaEqltrmCmprList` | `innerQotaEqltrmCmprAssetsListApi` | `presentnYm`(`YYYYMM`) | — | **URL 예외 #2b**; **단위: `백만원`** |
| 15 | `15091905` | `holdingGenFinCompSttusList` | `holdingGenFinCompSttusListApi` | `presentnYm`(`YYYYMM`) | — | 6월·12월 기준; 지주회사 재무현황 |
| 16 | `15091909` | `holdingProgCompSttusList` | `holdingProgCompStusListApi` | `presentnYm`(`YYYYMM`) | `jurirno`, `bizrno` | 6월·12월 기준; **URL 예외 #1**(`Stus` 단수 `t`) |

---

## 자주 묻는 질문 (FAQ)

**Q1. 왜 MCP 도구는 5개인데 지원 API는 16개인가요?**  
MCP 도구가 16개로 늘어나면 에이전트의 도구 스키마 토큰 소모와 선택 오류가 커집니다. `egroup_list_operations`로 명세를 확인하고 `egroup_query` 하나로 16개 오퍼레이션 모두를 일관된 타입 검증·페이지네이션·출처 구조로 조회하도록 설계했습니다.

**Q2. 프로젝트 폴더에 `.env` 파일을 두었는데 키를 인식하지 못합니다.**  
의도된 보안 동작입니다. 작업 디렉터리의 임의 `.env` 자동 로드로 인한 의도치 않은 키 주입을 막기 위해 `std::env::var`만 읽습니다. 셸에서 `export` / `$env:`로 설정하거나 MCP 클라이언트 설정의 `env` / `env_vars` 블록을 사용하세요.

**Q3. OpenDART `corpCode.xml`만으로 공정위 데이터와 바로 조인할 수 있나요?**  
아니요. OpenDART `corpCode.xml`에는 13자리 법인등록번호(`jurir_no`)가 포함되어 있지 않습니다. 반드시 `lookup-dart company`(`company.json`)로 조회한 기업개황 레코드를 사용해 정규화 13자리 법인등록번호로 조인해야 하며, 동명 법인 추측 조인은 데이터 오염 방지를 위해 금지되어 있습니다.

**Q4. `typeOfBusinessCompSttusListApi`(`15091902`)를 2024년 이후 기준으로 조회하면 빈 결과가 나옵니다.**  
공공데이터포털 공식 안내에 따라 해당 서비스는 `202305`(2023년)까지만 제공됩니다. `202305` 이후 기간을 조회하면 정상 빈 결과(`items: []`)와 함께 공식 컷오프 안내 경고가 `warnings`에 기록됩니다.

**Q5. Windows Excel에서 CSV 파일을 열면 한글이 깨집니다.**  
기본 `--format csv`는 데이터 파이프라인 표준인 UTF-8(BOM 없음)으로 출력됩니다. Windows Excel에서 바로 열어야 할 때는 `--format csv --csv-bom`을 함께 지정하세요.

**Q6. 사내 보안 정책 환경에서 공정위 조회는 되는데 OpenDART 실시간 조회만 TLS 오류가 날 수 있나요?**  
네. 공식 `opendart.fss.or.kr` 서버가 현재 TLS 1.3과 `ECDHE` 스위트를 받지 않고 비-ECDHE TLS 1.2 스위트로만 협상하기 때문에, 호스트 OS 정책에서 비-ECDHE TLS 1.2 암호 스위트를 전면 차단한 경우 실시간 OpenDART 연결만 제한될 수 있습니다([docs/COMPATIBILITY.md](docs/COMPATIBILITY.md)).

---

## 문서, 출처 및 라이선스

- **코드 라이선스**: [MIT License](LICENSE) (원천 공공데이터 이용약관과 별개)
- **제3자 오픈소스·OpenSSL 및 참고 프로젝트 고지**: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — 공개 한국 금융/데이터 MCP 생태계의 [`dolseom/gongsi-mcp`](https://github.com/dolseom/gongsi-mcp) 및 [`YoungsoonLee/korea-data-mcp`](https://github.com/YoungsoonLee/korea-data-mcp)를 공개 API 대조 및 문서 구성 참고 자료로만 참조하였으며, 코드는 100% 독립 구현되었습니다.
- **상세 기술 문서**:
  - 공식 API 명세·단위·예외 및 공공데이터 이용약관: [docs/OFFICIAL_API_TERMS.md](docs/OFFICIAL_API_TERMS.md)
  - 문자 인코딩·BOM·유니코드 경로 규격: [docs/ENCODING.md](docs/ENCODING.md)
  - OS·TLS·MCP 프로토콜·클라이언트 호환성 매트릭스: [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md)
  - 보안 정책 및 취약점 제보: [SECURITY.md](SECURITY.md) · 기여 가이드: [CONTRIBUTING.md](CONTRIBUTING.md) · 변경 이력: [CHANGELOG.md](CHANGELOG.md)
