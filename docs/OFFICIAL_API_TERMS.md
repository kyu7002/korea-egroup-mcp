# Official API Sources, Terms & Technical Constraints (`OFFICIAL_API_TERMS`)

This document consolidates the official API endpoints, parameter specifications, XML/encoding behavior, error codes, URL exceptions, monetary units, and terms-of-use constraints implemented by `korea-egroup-mcp`.

---

## 1. Official Endpoints & Portal Links

### 1.1 KFTC Enterprise Group Portal OpenAPI (공정거래위원회 기업집단포털)
- **Base URL**: `https://apis.data.go.kr/1130000`
- **Portal Spec URL Template**: `https://www.data.go.kr/data/{data_id}/openapi.do`
- **Protocol**: HTTPS `GET`, XML response, common pagination parameters `pageNo` (`>= 1`) and `numOfRows` (`1..=1000`, `korea-egroup-mcp` default `100`).
- **Credentials**: Issued via [공공데이터포털 (`data.go.kr`)](https://www.data.go.kr/) after account registration and service utilization approval (활용신청) for each dataset.
  - **Decoding vs. Encoding Key**: `data.go.kr` issues both a Decoding key and an Encoding key. Pass the key via `EGROUP_API_KEY` (or `DATA_GO_KR_API_KEY`). `korea-egroup-mcp` checks `is_pre_percent_encoded` (`src/client.rs`) so pre-encoded keys (`%2B`, `%2F`, `%3D`, etc.) are not double-encoded while raw Decoding keys are safely percent-encoded once.

### 1.2 OpenDART API (금융감독원 전자공시시스템, Optional)
- **Base URL**: `https://opendart.fss.or.kr/api/`
- **`company.json` (기업개황)**: `https://opendart.fss.or.kr/guide/detail.do?apiGrpCd=DS001&apiId=2019002`
  - Query params: `crtfc_key` (40 chars), `corp_code` (8-digit padded corporate code).
  - Returns JSON including `jurir_no` (13-digit corporate registration number), `bizr_no` (10-digit business registration number), `stock_code`, `corp_name`, etc.
- **`corpCode.xml` (고유번호 마스터 ZIP)**: `https://opendart.fss.or.kr/guide/detail.do?apiGrpCd=DS001&apiId=2019018`
  - Query param: `crtfc_key`.
  - Returns a binary ZIP containing `CORPCODE.xml` (`corp_code`, `corp_name`, `corp_eng_name`, `stock_code`, `modify_date`).
  - **Critical Limitation**: `corpCode.xml` **never** contains `jurir_no`. On errors (e.g., invalid `crtfc_key`), OpenDART returns **HTTP 200** with `application/xml` (`<result><status>100</status><message>...</message></result>`) instead of a ZIP archive.

---

## 2. Complete 15 Services / 16 Operations Reference

Every entry below matches `src/registry.rs` (`all_operations()`).

| # | `OperationId` (`operation_path`) | Data ID | Spec URL | `service_path` | `serviceKey` Param | `root_tag` / `item_tag` | Required Params (excl. key/paging) | Optional Params | Schedule & Notes |
|---|---|---|---|---|---|---|---|---|---|
| 1 | `publicYmListApi` | `15091910` | [15091910](https://www.data.go.kr/data/15091910/openapi.do) | `publicYmList` | `ServiceKey` | `publicYmList` / `publicYm` | None | `jobSeCode` (`0001`\|`0003`), `presentnYear` (`YYYY`) | Updated monthly; discovers valid `othbcYm` (`YYYYMM`) periods |
| 2 | `appnGroupSttusListApi` | `15091886` | [15091886](https://www.data.go.kr/data/15091886/openapi.do) | `appnGroupSttusList` | `ServiceKey` | `appnGroupSttusList` / `appnGroupSttus` | `presentnYear` (`YYYYMM`) | None | As of May 1 annually (`매년 5월 1일 기준`) |
| 3 | `appnGroupAssetsListApi` | `15091890` | [15091890](https://www.data.go.kr/data/15091890/openapi.do) | `appnGroupAssetsList` | `ServiceKey` | `appnGroupAssetsList` / `appnGroupAssets` | `presentnYear` (`YYYYMM`) | `unityGrupCode` (8 chars) | As of May 1 annually; **Unit: `10억원`** (comma-formatted strings preserved) |
| 4 | `appnGroupAffiListApi` | `15091891` | [15091891](https://www.data.go.kr/data/15091891/openapi.do) | `appnGroupAffiList` | `ServiceKey` | `appnGroupAffiList` / `appnGroupAffi` | `presentnYear` (`YYYYMM`) | `unityGrupCode` (8 chars) | As of May 1 annually; conditional fields omitted when filtered |
| 5 | `affiliationCompSttusListApi` | `15091894` | [15091894](https://www.data.go.kr/data/15091894/openapi.do) | `affiliationCompSttusList` | `ServiceKey` | `affiliationCompSttusList` / `affiliationCompSttus` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno` (13 digits), `bizrno` (10 digits) | As of May 1 annually; conditional fields omitted when filtered |
| 6 | `financeCompSttusListApi` | `15091895` | [15091895](https://www.data.go.kr/data/15091895/openapi.do) | `financeCompSttusList` | `ServiceKey` | `financeCompSttusList` / `financeCompSttus` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | As of May 1 annually; **Swagger unit unspecified** (conventionally `백만원`; raw strings preserved) |
| 7 | `executiveCompSttusListApi` | `15091898` | [15091898](https://www.data.go.kr/data/15091898/openapi.do) | `executiveCompSttusList` | `ServiceKey` | `executiveCompSttusList` / `executiveCompSttus` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | As of May 1 annually |
| 8 | `stockholderCompSttusListApi` | `15091900` | [15091900](https://www.data.go.kr/data/15091900/openapi.do) | `stockholderCompSttusList` | `ServiceKey` | `stockholderCompSttusList` / `stockholderCompSttus` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | As of May 1 annually; shares (`주`) & ownership rates (`%`) preserved verbatim |
| 9 | `typeOfBusinessCompSttusListApi` | `15091902` | [15091902](https://www.data.go.kr/data/15091902/openapi.do) | `typeOfBusinessCompSttusList` | `ServiceKey` | `typeOfBusinessCompSttusList` / `typeOfBusinessCompSttus` | `presentnYear` (`YYYYMM`) | `unityGrupCode`, `jurirno`, `bizrno` | **Cutoff `202305`**: official notice states data provided only through 2023 |
| 10 | `tyAssetsRentDelngDtlsListApi` | `15093659` | [15093659](https://www.data.go.kr/data/15093659/openapi.do) | `tyAssetsRentDelngDtlsList` | `serviceKey` | `tyAssetsRentDelngDtlsList` / `tyAssetsRentDelngDtls` | None | `pdBeginPresentnYm` (`YYYYMMDD`), `pdEndPresentnYm` (`YYYYMMDD`), `unityGrupCode`, `bizrno`, `jurirno` | Updated within first 10 days monthly; **Legacy Name**: URL says `tyAssetsRentDelngDtlsList`, actual data is affiliation incorporation/exclusion/deferral changes |
| 11 | `grupRotatInvstmntListApi` | `15093661` | [15093661](https://www.data.go.kr/data/15093661/openapi.do) | `grupRotatInvstmntList` | `serviceKey` | `grupRotatInvstmntList` / `grupRotatInvstmnt` | `presentnYm` (`YYYYMM`) | None | Annually Aug–Sep (`매년 8~9월 기준`) |
| 12 | `sllInnerQotaListApi` | `15093663` | [15093663](https://www.data.go.kr/data/15093663/openapi.do) | `sllInnerQotaList` | `serviceKey` | `sllInnerQotaList` / `sllInnerQota` | `presentnYm` (`YYYYMM`) | None | Annually Aug–Sep; **Unit: `백만원`** (comma-formatted strings preserved) |
| 13 | `innerQotaEqltrmCmprUnityListApi` | `15093666` | [15093666](https://www.data.go.kr/data/15093666/openapi.do) | `innerQotaEqltrmCmprList` | `serviceKey` | `innerQotaEqltrmCmprUnityList` / `innerQotaEqltrmCmprUnity` | `unityGrupCode` (8 chars) | None | Annually Aug–Sep; **URL Exception #2a**; **Unit: `백만원`** |
| 14 | `innerQotaEqltrmCmprAssetsListApi` | `15093666` | [15093666](https://www.data.go.kr/data/15093666/openapi.do) | `innerQotaEqltrmCmprList` | `serviceKey` | `innerQotaEqltrmCmprAssetsList` / `innerQotaEqltrmCmprAssets` | `presentnYm` (`YYYYMM`) | None | Annually Aug–Sep; **URL Exception #2b**; **Unit: `백만원`** |
| 15 | `holdingGenFinCompSttusListApi` | `15091905` | [15091905](https://www.data.go.kr/data/15091905/openapi.do) | `holdingGenFinCompSttusList` | `ServiceKey` | `holdingGenFinCompSttusList` / `holdingGenFinCompSttus` | `presentnYm` (`YYYYMM`) | None | Annually Jun (1st) & Dec (2nd); **Swagger unit unspecified** (conventionally `백만원`) |
| 16 | `holdingProgCompStusListApi` | `15091909` | [15091909](https://www.data.go.kr/data/15091909/openapi.do) | `holdingProgCompSttusList` | `serviceKey` | `holdingProgCompSttusList` / `holdingProgCompSttus` | `presentnYm` (`YYYYMM`) | `jurirno` (13 digits), `bizrno` (10 digits) | Annually Jun (1st) & Dec (2nd); **URL Exception #1**: single `t` in `Stus` |

### Operation Resolution Rules (`resolve_operation`)
- Accepts any of the **16 exact `operation_path`** names or any of the **14 unambiguous `service_path`** names.
- Explicitly **rejects**:
  - `holdingProgCompSttusListApi` (double `tt` typo — live gateway returns HTTP 400 `NO_OPENAPI_SERVICE_ERROR (12)`).
  - `innerQotaEqltrmCmprList` (ambiguous `service_path` shared by `innerQotaEqltrmCmprUnityListApi` and `innerQotaEqltrmCmprAssetsListApi` — caller must specify the exact `operation_path`).

---

## 3. Known KFTC API Quirks & Constraints

1. **URL Exception #1 (`15091909`)**: Service path is `holdingProgCompSttusList` (`tt`), while the live operation path is `holdingProgCompStusListApi` (single `t`). Calling `holdingProgCompSttusListApi` fails at the gateway with HTTP 400 `NO_OPENAPI_SERVICE_ERROR` (`reasonCode=12`). The XML item tag may appear as `<holdingProgCompSttus>` or `<holdingProgCompStus>`, both of which are handled by `src/xml.rs`.
2. **URL Exception #2 (`15093666`)**: One service (`innerQotaEqltrmCmprList`) hosts two distinct operations with different required filters: `innerQotaEqltrmCmprUnityListApi` (`unityGrupCode`) and `innerQotaEqltrmCmprAssetsListApi` (`presentnYm`).
3. **Legacy Naming Mismatch (`15093659`)**: The path `tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi` reflects a legacy endpoint name; the returned payload actually reports designated enterprise group affiliate incorporation, exclusion, and deferral changes (`psitnCmpnyChangeSeCode`: `0001`/`0002`/`0003`).
4. **Post-`202305` Availability Cutoff (`15091902`)**: Per the official portal notice (`※ 해당 서비스는 업무 변도에 따라 2023년까지만 자료 제공`), `typeOfBusinessCompSttusListApi` has `availability_cutoff = Some("202305")`. Querying periods after `202305` may legitimately return `totalCount=0` with a warning emitted by `korea-egroup-mcp`.
5. **Conditional Response Field Omission**: Operations accepting filter parameters (`unityGrupCode`, `jurirno`, `bizrno` — e.g., `15091890`, `15091891`, `15091894`, `15091895`, `15091898`, `15091900`, `15091902`, `15091909`) may omit identification elements (`unityGrupNm`, `unityGrupCode`, `entrprsNm`, `jurirno`, `rprsntvNm`, `fnncSeNm`) from XML items when those filters are supplied in the request.
6. **Monetary Units & Comma Formatting**:
   - `15091890` (`appnGroupAssetsListApi`): `10억원` (KRW billions)
   - `15093663` (`sllInnerQotaListApi`), `15093666` (`innerQotaEqltrmCmpr*`): `백만원` (KRW millions)
   - `15091895` (`financeCompSttusListApi`), `15091905` (`holdingGenFinCompSttusListApi`): unit omitted in Swagger specification (conventionally `백만원`)
   - Amounts may include thousands separators (e.g., `"457,305"`). `korea-egroup-mcp` preserves every raw string untouched and provides `parse_korean_decimal` (`rust_decimal`) alongside `unit_note` provenance metadata.

---

## 4. XML Envelopes, Character Encodings & Error Classification

- **3 Supported XML Envelopes (`XmlEnvelopeKind`)**:
  1. `FlatOperationRoot`: `<{operationRoot}><numOfRows>...<pageNo>...<resultCode>...<resultMsg>...<totalCount>...<{itemTag}>...</{itemTag}></{operationRoot}>` (official `.docx` guides)
  2. `ResponseFlat`: `<response><resultCode>...<{itemTag}>...</{itemTag}></response>` (Swagger JSON model)
  3. `ResponseHeaderBodyItems`: `<response><header>...</header><body><items><item>...</item></items></body></response>` (standard `data.go.kr` wrapper)
- **Encodings**: Strict decoding via `encoding_rs` following BOM (`UTF-8`/`UTF-16BE`/`UTF-16LE`), XML declaration `encoding="..."`, and HTTP `Content-Type` `charset=` (`UTF-8`, `EUC-KR`, `CP949`).
- **4-Way Error & Empty-Result Classification**:
  1. **HTTP `401` / `403`** (`HttpAuthDenied`): Missing key (`401`) or unregistered/denied key (`403` + optional `<OpenAPI_ServiceResponse>`).
  2. **Gateway `<OpenAPI_ServiceResponse>` XML** (`GatewayXmlError`): Non-401/403 gateway errors (e.g., `10` `INVALID_REQUEST_PARAMETER_ERROR`, `12` `NO_OPENAPI_SERVICE_ERROR`, `20` `SERVICE_ACCESS_DENIED_ERROR`, `22` `LIMITED_NUMBER_OF_SERVICE_REQUESTS_EXCEEDS_ERROR`, `23` `LIMITED_NUMBER_OF_SERVICE_REQUESTS_PER_SECOND_EXCEEDS_ERROR`, `29` `BLACKLIST_IP_ACCESS_ERROR`, `30` `SERVICE_KEY_IS_NOT_REGISTERED_ERROR`, `31` `DEADLINE_HAS_EXPIRED_ERROR`, `32` `UNREGISTERED_IP_ERROR`, `97` `Nullpointer Exception`, `99` `UNKNOWN_ERROR`).
  3. **Service `resultCode != "00"`** (`ServiceXmlError`): Application-level error codes returned inside `<resultCode>`/`<resultMsg>`.
  4. **Normal Empty Result**: `resultCode == "00"` with `totalCount == 0` / empty items — succeeds cleanly with 0 rows rather than raising an error.

---

## 5. DART Join Semantics & Safety Limits

- **Normalized 13-Digit Key Only**: `normalize_jurir_no` strips `-` and whitespace and requires exactly 13 ASCII digits (`0..=9`), preserving leading zeros. `corp_code` (8 digits), `stock_code` (6 digits), `bizrno` (10 digits), and `unityGrupCode` (8 chars) are preserved as strings.
- **No Corporate-Name Auto-Join**: `join_ftc_with_dart` joins strictly on normalized 13-digit `jurirno` ↔ `jurir_no`. Same-name candidates are never auto-joined and are surfaced only as diagnostic notes on `Unmatched` rows.
- **Holding Company Subsidiary Rule (Op 16)**: When subsidiary columns (`cdpnyJurirno`, `cdpnyNm`, `hldcpSeNm`, `parentJurirno`) are present, only `cdpnyJurirno` is used for the join — never falling back to the holding company's `jurirno` or `parentJurirno`.
- **Explicit `JoinStatus`**: `MatchedExact`, `MatchedRenamed`, `AmbiguousDuplicate`, `Unmatched`.
- **Rate Limits & Resource Budgets**:
  - Default `FetchBudget`: `max_pages = 50`, `max_requests = 50`, `max_bytes = 50 MiB`, `rate_limit_per_sec = 10`.
  - Default `ClientConfig`: `timeout = 30s`, `connect_timeout = 10s`, `max_response_bytes = 10 MiB`.
  - Default `ZipLimits` (`corpCode.xml`): `max_compressed_bytes = 10 MiB`, `max_uncompressed_bytes = 64 MiB`, `max_entries = 10`, `max_compression_ratio = 100`.

---

## 6. Legal & Portal Terms of Use Compliance

- Use of KFTC Enterprise Group Portal OpenAPIs is governed by the **공공데이터의 제공 및 이용 활성화에 관한 법률 (공공데이터법)** and the `data.go.kr` Terms of Use (이용약관) and dataset-specific license conditions displayed on each `https://www.data.go.kr/data/{ID}/openapi.do` page.
- Use of OpenDART APIs is governed by the Financial Supervisory Service (금융감독원) OpenDART Terms of Use (`https://opendart.fss.or.kr/`).
- Users and downstream applications must:
  - Obtain and use their own authorized API keys under their own portal quotas and rate limits.
  - Preserve source attribution (`provenance` metadata) and respect dataset-specific redistribution/commercial restrictions.
  - Never commit raw API responses, API keys, or private corporate research datasets into public repositories.
