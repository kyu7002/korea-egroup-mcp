# korea-egroup-mcp

**한국어** · [English](README.en.md)

[![CI on main](https://github.com/kyu7002/korea-egroup-mcp/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kyu7002/korea-egroup-mcp/actions/workflows/ci.yml?query=branch%3Amain)
[![crates.io](https://img.shields.io/crates/v/korea-egroup-mcp)](https://crates.io/api/v1/crates/korea-egroup-mcp)
[![MIT License](https://img.shields.io/github/license/kyu7002/korea-egroup-mcp)](LICENSE)

공정거래위원회 기업집단포털의 공개 API를 조회하는 Rust CLI 겸 로컬 MCP 서버입니다. 공정위 API 15개 서비스의 오퍼레이션 16개를 조회하고, 공정위 자료와 금융감독원 OpenDART 기업개황을 법인등록번호로 조인합니다. 공식 API 명세를 바탕으로 독립 구현했으며 공정위·공공데이터포털·금융감독원의 공식 소프트웨어나 제휴 제품이 아닙니다.

공식 MCP Registry 식별자는 [`mcp-name: io.github.kyu7002/korea-egroup-mcp`](https://registry.modelcontextprotocol.io/v0.1/servers/io.github.kyu7002%2Fkorea-egroup-mcp/versions/0.1.1)입니다.

[빠른 시작](#빠른-시작) · [MCP 도구](#mcp-도구) · [CLI 예제](#cli-예제) · [문제 해결](#문제-해결)

## 빠른 시작

Cargo가 있다면 설치 후 키 없이 오퍼레이션 목록을 확인하세요.

```bash
cargo install korea-egroup-mcp --version 0.1.1 --locked
korea-egroup-mcp --version
korea-egroup-mcp operations --format json
```

[설치 안내](docs/INSTALL.md)에서 Windows·macOS·Linux용 바이너리 다운로드, SHA-256 확인, 소스 빌드, API 키 설정, Antigravity·Codex·Claude Code 연결 방법을 확인할 수 있습니다. [v0.1.1 릴리스](https://github.com/kyu7002/korea-egroup-mcp/releases/tag/v0.1.1)에는 OS별 x64·ARM64 파일이 있습니다. 공정위 실시간 조회에는 데이터셋별 활용 승인을 받은 공공데이터포털 키가 필요합니다. OpenDART 실시간 조회에는 별도 키가 필요합니다.

## MCP 도구

클라이언트는 `korea-egroup-mcp mcp`를 로컬 프로세스로 실행합니다. 서버는 표준 입출력(stdio)으로 UTF-8 JSON-RPC 메시지를 주고받고 진단 로그는 표준 오류로 보냅니다. 먼저 `egroup_list_operations`로 허용 인자와 단위를 확인한 뒤 `egroup_query`에서 오퍼레이션을 선택하세요.

| MCP 도구 | 필요한 키 | 주요 입력과 역할 |
| --- | --- | --- |
| `egroup_list_operations` | 없음 | `filter`로 오퍼레이션, 인자, 단위 확인 |
| `egroup_get_public_ym` | 공정위 | `job_se_code`(`0001` 또는 `0003`), `presentn_year`(`YYYY`), `check_ym`(`YYYYMM`)로 공개년월(`othbcYm`) 확인 |
| `egroup_query` | 공정위 | `operation`으로 오퍼레이션을 선택합니다. 오퍼레이션에 따라 `presentn_year`, `presentn_ym`, `unity_grup_code`, `jurirno`, `bizrno` 등을 지정합니다. `fetch_all`과 `check_freshness`를 지원합니다. |
| `egroup_join_dart` | 없음 | `ftc_path`와 `ftc_records` 중 하나, `dart_path`와 `dart_companies` 중 하나를 지정해 법인등록번호로 조인합니다. |
| `egroup_lookup_opendart` | OpenDART | `mode: "company"`에는 8자리 `corp_code`, `mode: "corp_code"`에는 선택 검색어 `query` 또는 `corp_name`을 사용합니다. |

도구는 읽기 전용으로 표시되며 외부 API의 데이터를 변경하지 않습니다. 파일을 읽는 오프라인 조인과 선택적 디스크 캐시는 서버 작업 디렉터리 안에서 동작합니다. 지원하는 인자와 오퍼레이션별 조건은 [공식 API와 오퍼레이션 목록](docs/OFFICIAL_API_TERMS.md)을 참고하세요.

## CLI 예제

아래 회사명과 코드는 가상 예시입니다. 실시간 조회에는 확인한 공개년월과 조회 대상의 코드를 사용하세요. `public-ym`에서 `--presentn-year`는 `YYYY`이며, 개별 조회는 오퍼레이션에 따라 `--presentn-year` 또는 `--presentn-ym`에 `YYYYMM`을 지정합니다. `--all-pages` 또는 `--all-pages=true`로 페이지를 이어서 조회할 수 있습니다.

```bash
korea-egroup-mcp public-ym --job-se-code 0001 --presentn-year 2026 --format json
korea-egroup-mcp query appnGroupAffiListApi --presentn-year 202605 --unity-grup-code K0000001 --all-pages=true --format json
korea-egroup-mcp query financeCompSttusListApi --presentn-year 202605 --unity-grup-code K0000001 --format csv --csv-bom --output finance_excel.csv
korea-egroup-mcp query holdingProgCompStusListApi --presentn-ym 202606 --check-freshness --cache-dir .egroup-cache
korea-egroup-mcp join-dart --ftc-input ftc_affiliates.json --dart-input dart_companies.json --format json
korea-egroup-mcp lookup-dart company --corp-code 00000001 --format json
korea-egroup-mcp lookup-dart corp-code --query "Example Company" --format json
```

조인에는 `jurir_no`가 들어 있는 OpenDART `company.json` 기업개황 레코드를 사용합니다. `corpCode.xml`은 고유번호 검색용이며 `jurir_no`를 제공하지 않습니다. 서버는 정규화한 13자리 `jurirno`와 `jurir_no`로만 연결하고 회사명으로 추정하지 않습니다. 결과는 일치, 상호 변경, 중복 후보, 미일치 상태를 구분합니다(`MatchedExact`, `MatchedRenamed`, `AmbiguousDuplicate`, `Unmatched`).

## 아키텍처

```mermaid
flowchart TB
    Client["MCP 클라이언트"] -->|stdio JSON-RPC| Server["MCP 도구 5개"]
    Terminal["터미널"] --> CLI["CLI"]
    Server --> Core["공용 코어: 인자 검증, XML, 페이지 조회"]
    CLI --> Core
    Core -->|rustls| FTC["공정위 기업집단 OpenAPI"]
    Core -->|native-tls, 선택| DART["금융감독원 OpenDART"]
    Core <-->|선택적 캐시 또는 오프라인 조인| Files["작업 디렉터리의 파일"]
```

공용 코어는 오퍼레이션별 조회 인자와 페이지 예산을 검증합니다. XML을 디코딩할 때 BOM, 선언, HTTP `charset`의 충돌을 검사합니다. 조회 결과는 금액과 식별자의 원문 문자열을 보존하고 `provenance`에 응답의 SHA-256 등 출처 정보를 기록합니다. [인코딩과 출력 규격](docs/ENCODING.md) · [플랫폼·TLS·프로토콜 검증 범위](docs/COMPATIBILITY.md)

## 문제 해결

| 증상 | 확인할 곳 |
| --- | --- |
| 실행 파일을 찾을 수 없습니다. | OS와 아키텍처에 맞는 파일인지 확인하고, MCP 설정에 실행 파일의 절대 경로를 지정하세요. [설치 안내](docs/INSTALL.md) |
| `.env`를 만들었지만 키를 읽지 못합니다. | 서버는 실행 프로세스의 환경변수를 읽습니다. 셸에서 변수를 설정하거나 클라이언트가 서버에 전달하도록 설정하세요. 공정위 API는 데이터셋별 활용 승인도 필요합니다. |
| 업종 현황(`15091902`)의 최신 결과가 비어 있습니다. | `typeOfBusinessCompSttusListApi`의 제공 상한은 `202305`입니다. 다른 조회의 경우 결과의 `warnings`와 `provenance`에서 기준 기간과 페이지 제한을 확인하세요. |
| Windows Excel에서 CSV 한글이 깨집니다. | `--format csv --csv-bom`으로 UTF-8 BOM을 붙여 출력하세요. |
| OpenDART만 TLS 연결에 실패합니다. | 플랫폼 TLS 정책에서 OpenDART가 사용해 온 TLS 1.2 암호군을 허용하는지 확인하세요. 인증서 검증과 시스템 보안 정책을 유지하고, 기존 기업개황 파일이 있다면 오프라인으로 조인하세요. [TLS 호환성](docs/COMPATIBILITY.md) |

## 이용 조건과 제보

코드는 [MIT 라이선스](LICENSE)로 배포합니다. 조회한 데이터의 이용·재배포 조건은 [원천 기관의 약관과 데이터셋별 안내](docs/OFFICIAL_API_TERMS.md)를 따릅니다. 공개 이슈나 예제에는 API 키와 실제 응답을 넣지 말고 합성 데이터를 사용하세요. 취약점은 [보안 정책](SECURITY.md)의 비공개 경로로 제보하세요.

[기여 안내](CONTRIBUTING.md) · [문서 작성 가이드](docs/WRITING_GUIDE.md) · [변경 이력](CHANGELOG.md) · [외부 구성요소와 참고 자료](THIRD_PARTY_NOTICES.md)
