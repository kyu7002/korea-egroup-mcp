# Synthetic E2E Fixture Corpus (`tests/fixtures/e2e/`)

> **100% Synthetic Data Policy**: Every file in this directory is 100% synthetically constructed from official FTC `data.go.kr` OpenAPI schemas (`.docx` guides & Swagger definitions) and OpenDART schemas (`2019002`, `2019018`). **Zero** real company names, real corporate registration numbers (`jurirno`), real business registration numbers (`bizrno`), real executive names, real API keys, or real fetched API responses exist anywhere in this corpus.

---

## 1. Synthetic Test Universe

All FTC XML fixtures, DART JSON/ZIP fixtures, and security test vectors share a consistent synthetic entity graph so cross-operation and DART join tests (Tiers 1–4) connect deterministically:

| Entity / Credential Role | Synthetic Identifiers | Purpose |
|---|---|---|
| Dummy FTC API Keys | `SYNTHETIC_DUMMY_KEY_DO_NOT_USE`, `SYNTHETIC_FALLBACK_KEY_0002`, `SYNTHETIC+KEY/TEST=01` | Auth failure simulation, fallback precedence, URL-encoding redaction |
| Dummy OpenDART API Keys | `SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000`, `SYNTHETIC_DART_FALLBACK_KEY_000000000001` | OpenDART lookup mock & secret redaction |
| Enterprise Group 1 | `unityGrupCode="K9000001"`, `unityGrupNm="합성테스트그룹"`, `smerNm="홍길동테스트"`, `repreCmpny="(주)합성알파"` | Primary group queries, asset ranking, internal share comparison |
| Enterprise Group 2 | `unityGrupCode="K9000002"`, `unityGrupNm="가상샘플그룹"`, `smerNm="김가상테스트"`, `repreCmpny="(주)가상홀딩스"` | Multi-group pagination, circular shareholding, holding company structure |
| Company A (Leading Zero + Exact) | `entrprsNm="(주)합성알파"`, `jurirno="0012345678901"`, `bizrno="0012345678"`, `corp_code="00000001"`, `stock_code="000101"` | Leading-zero preservation & `MatchedExact` DART join |
| Company B (Renamed) | FTC `"(주)합성베타구명"` ↔ DART `"(주)합성베타신명"`, `jurirno="9900000000002"`, `bizrno="9900000002"`, `corp_code="00000002"`, `stock_code="000202"` | `MatchedRenamed` DART join status |
| Company C (Duplicate `jurir_no`) | FTC `"(주)합성감마"`, `jurirno="9900000000003"` ↔ DART `00000003` & `00000004` (both `jurir_no="9900000000003"`) | `AmbiguousDuplicate` DART join status |
| Company D (Same-Name Trap) | FTC `"(주)동명이인함정"` (`jurirno="9900000000004"`) vs DART `00000005` `"(주)동명이인함정"` (`jurir_no="9900000099999"`) | `Unmatched` status & anti-name-auto-join enforcement |
| Company E (Hyphenated Unlisted) | FTC `jurirno="9900000000005"` ↔ DART `00000006` (`jurir_no="990000-0000005"`, `stock_code=""`) | 13-digit normalization (`-` stripping) & empty `stock_code` preservation |
| Holding Hierarchy (H / S1 / G1) | Holding `"(주)가상홀딩스"` (`9900000000010`), Sub `"(주)합성자회사"` (`9900000000011`), Grandchild `"(주)합성손자회사"` (`9900000000012`) | `15091905` & `15091909` (`holdingProgCompStusListApi`) |

---

## 2. Directory Inventory

### `ftc/flat/` (16 Flat-Root `.docx`-Style XMLs, UTF-8)
- `01_publicYmList.xml` (`15091910`, root `publicYmList`, item `publicYm`)
- `02_appnGroupSttusList.xml` (`15091886`, root `appnGroupSttusList`, item `appnGroupSttus`)
- `03_appnGroupAssetsList.xml` (`15091890`, root `appnGroupAssetsList`, item `appnGroupAssets`, unit `10억원`)
- `04_appnGroupAffiList.xml` (`15091891`, root `appnGroupAffiList`, item `appnGroupAffi`)
- `05_affiliationCompSttusList.xml` (`15091894`, root `affiliationCompSttusList`, item `affiliationCompSttus`)
- `06_financeCompSttusList.xml` (`15091895`, root `financeCompSttusList`, item `financeCompSttus`)
- `07_executiveCompSttusList.xml` (`15091898`, root `executiveCompSttusList`, item `executiveCompSttus`)
- `08_stockholderCompSttusList.xml` (`15091900`, root `stockholderCompSttusList`, item `stockholderCompSttus`)
- `09_typeOfBusinessCompSttusList.xml` (`15091902`, root `typeOfBusinessCompSttusList`, item `typeOfBusinessCompSttus`, `<=202305` caveat)
- `10_tyAssetsRentDelngDtlsList.xml` (`15093659`, root `tyAssetsRentDelngDtlsList`, item `tyAssetsRentDelngDtls`, affiliation changes)
- `11_grupRotatInvstmntList.xml` (`15093661`, root `grupRotatInvstmntList`, item `grupRotatInvstmnt`)
- `12_sllInnerQotaList.xml` (`15093663`, root `sllInnerQotaList`, item `sllInnerQota`, unit `백만원`)
- `13_innerQotaEqltrmCmprUnityList.xml` (`15093666` Exception #2a, root `innerQotaEqltrmCmprUnityList`, item `innerQotaEqltrmCmprUnity`, unit `백만원`)
- `14_innerQotaEqltrmCmprAssetsList.xml` (`15093666` Exception #2b, root `innerQotaEqltrmCmprAssetsList`, item `innerQotaEqltrmCmprAssets`, unit `백만원`)
- `15_holdingGenFinCompSttusList.xml` (`15091905`, root `holdingGenFinCompSttusList`, item `holdingGenFinCompSttus`)
- `16_holdingProgCompStusList.xml` (`15091909` Exception #1 single-`t`, root `holdingProgCompStusList`, item `holdingProgCompSttus`)

### `ftc/wrapper/` (16 Swagger `<response>` Wrapper XMLs + Standard `header/body/items/item`)
- `01_publicYmList_response.xml` .. `16_holdingProgCompStusList_response.xml`
- `standard_header_body_items_appnGroupSttus.xml` (`<response><header>...</header><body><items><item>...</item></items>...</body></response>`)

### `ftc/errors/` (HTTP / Gateway / Service / Normal Empty Fixtures)
- `http_401_missing_key.txt` — HTTP 401 plain text (`X-Trace-Id`)
- `http_403_unregistered_key_30.xml` — HTTP 403 `<OpenAPI_ServiceResponse>` (`returnReasonCode=30`)
- `http_400_url_exception_wrong_sttus_12.xml` — HTTP 400 `NO_OPENAPI_SERVICE_ERROR` (`returnReasonCode=12`, models wrong `Sttus` path)
- `gateway_error_22_rate_limit.xml` — `<OpenAPI_ServiceResponse>` daily rate limit (`22`)
- `gateway_error_23_per_sec_limit.xml` — `<OpenAPI_ServiceResponse>` per-second limit (`23`)
- `service_error_10_invalid_param.xml` — `<response><resultCode>10</resultCode>...`
- `service_error_99_unknown.xml` — `<response><resultCode>99</resultCode>...`
- `http_200_html_error_page.html` — HTTP 200 HTML error page (non-XML response classification)
- `empty_normal_totalCount_0.xml` — Valid empty response (`<response><resultCode>00</resultCode>...<totalCount>0</totalCount></response>`)
- `15091902_post_202305_empty.xml` — Post-`202305` empty response for `typeOfBusinessCompSttusListApi`

### `ftc/edge/` (Encoding, Numeric, Conditional Fields, Pagination, Malformed/Oversized)
- `euc_kr_cp949_appnGroupSttusList.xml` — Genuine CP949/EUC-KR encoded bytes (`<?xml version="1.0" encoding="EUC-KR"?>`, root `appnGroupSttusList`, fails strict UTF-8)
- `euc_kr_cp949_tyAssetsRentDelngDtlsList.xml` — Genuine CP949/EUC-KR encoded bytes (`<?xml version="1.0" encoding="EUC-KR"?>`, root `tyAssetsRentDelngDtlsList`, fails strict UTF-8)
- `euc_kr_corrupt_bytes.xml` — Declared `EUC-KR` with invalid byte sequence
- `comma_and_leading_zeros_finance.xml` — Leading-zero IDs, comma amounts, negative decimal, `"N/A"`, unknown extra tag
- `conditional_omitted_fields_assets.xml` — Filtered `appnGroupAssetsListApi` omitting `unityGrupNm`/`unityGrupCode`
- `conditional_omitted_fields_affiliation.xml` — Filtered `affiliationCompSttusListApi` omitting company/group identity tags
- `conditional_omitted_fields_holding_prog.xml` — Filtered `holdingProgCompStusListApi` omitting `unityGrupNm`/`jurirno`/`fnncSeNm`
- `page_1_of_2.xml` & `page_2_of_2.xml` — Consistent 2-page sequence for `affiliationCompSttusList` (`totalCount=3`)
- `finance_page_1_of_2.xml` & `finance_page_2_of_2.xml` — Consistent 2-page sequence for `financeCompSttusList` (`numOfRows=2`, `totalCount=3`)
- `page_2_total_count_mismatch.xml` — `totalCount=99` mismatch on page 2
- `page_2_duplicate_items.xml` — Duplicate `jurirno=0012345678901` across page 1 and page 2
- `page_2_truncated_zero_items.xml` — `pageNo=2` with 0 items while `totalCount=4`
- `page_truncated_incomplete.xml` — Truncated EOF mid-tag XML
- `malformed_unclosed_xml.xml` — Malformed unclosed XML
- `oversized_xml_2mb.xml` — ~2.1 MiB valid XML for response byte limit testing

### `dart/` (Offline Join JSON + OpenDART `company.json` / `corpCode.xml` ZIP Fixtures)
- `company_exact_00000001.json` .. `company_hyphen_unlisted_00000006.json` — Individual `company.json` mock payloads (including duplicate `00000003`/`00000004` and hyphenated `00000006`)
- `companies_bundle.json` — 6-record bundle for offline DART join testing
- `companies_holding_bundle.json` — Holding hierarchy records (`00000010`..`00000012`)
- `company_invalid_jurir_cases.json` — Empty & 12-digit invalid `jurir_no` cases
- `opendart_error_013_nodata.json`, `opendart_error_100_invalid_field.json` — OpenDART JSON errors
- `corp_code_valid.zip` — Valid ZIP containing `CORPCODE.xml` (intentionally omits `jurir_no`, uses `<corp_eng_name>`)
- `corp_code_error_status_100.xml` — HTTP 200 XML error payload for `corpCode.xml`
- `corp_code_corrupt_not_zip.bin` — Non-ZIP magic bytes payload
- `corp_code_bomb_high_ratio.zip` — High compression ratio (~7.2 KiB / 7,360 B compressed → ~2.0 MiB / 2,054,267 B uncompressed, ~279x)
- `corp_code_bomb_multi_entry.zip` — 12-entry ZIP archive
- `corp_code_traversal_entry.zip` — ZIP containing `../evil.xml` entry for ZIP-slip traversal guard testing

### `security/` (Credential, CSV Injection, Path Traversal & Redirect Vectors)
- `dummy_credentials.json` — Synthetic dummy keys & percent-encoded forms
- `csv_formula_injection_affi.xml` — `=CMD(...)`, `+1+1`, `-2+3`, `@SUM(...)`, `\t=1+1`, quotes & commas
- `path_traversal_targets.json` — Disallowed traversal/external paths & valid relative paths inside isolated workspace root
- `redirect_responses.json` — HTTP `301`/`302`/`307`/`308` redirect trap specification (`http://127.0.0.1:{trap_port}/exfiltrate?serviceKey=leaked`)
