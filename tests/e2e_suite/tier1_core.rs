use crate::harness::{McpSession, isolated_workspace, run_cli, stage_fixture, tool_result_json};
use serde_json::{Value, json};

#[cfg(feature = "test-loopback")]
use crate::harness::loopback::{
    MockResponse, MockServer, collect_files_recursive, query_param, read_manifest_lines, sha256_hex,
};
#[cfg(feature = "test-loopback")]
use crate::harness::{
    DUMMY_DART_FALLBACK, DUMMY_DART_KEY, DUMMY_FTC_FALLBACK, DUMMY_FTC_KEY, DUMMY_FTC_PCT,
    DUMMY_FTC_SPECIAL, DUMMY_FTC_SPECIAL_PCT, all_dummy_secrets, assert_zero_secret_leaks_output,
    read_fixture_bytes,
};

// ============================================================================
// F17: XML Envelope, Encoding & Lossless String Preservation
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f17_01_flat_root_all_7_fields_intact() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let items = parsed["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    let first = &items[0];
    for field in [
        "unityGrupNm",
        "unityGrupCode",
        "smerNm",
        "repreCmpny",
        "sumCmpnyCo",
        "invstmntLmtt",
        "entrprsCl",
    ] {
        assert!(
            first.get(field).and_then(Value::as_str).is_some(),
            "missing field {field} in {first}"
        );
    }
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f17_02_standard_header_body_items_wrapper() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/wrapper/standard_header_body_items_appnGroupSttus.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["reported_total_count"], 1);
    let items = parsed["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["unityGrupCode"], "K9000001");
    assert_eq!(items[0]["unityGrupNm"], "합성테스트그룹");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f17_03_cp949_euc_kr_decoding() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/euc_kr_cp949_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_euc_kr(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(
        out.status.success(),
        "cp949 failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let items = parsed["items"].as_array().expect("items");
    assert_eq!(items[0]["unityGrupNm"], "합성테스트그룹");
    assert_eq!(items[0]["smerNm"], "홍길동테스트");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f17_04_comma_and_negative_decimal_verbatim() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/comma_and_leading_zeros_finance.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "financeCompSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let first = &parsed["items"][0];
    assert_eq!(first["assetsTotamt"], "1,234,567");
    assert_eq!(first["thstrmNtpfAmount"], "-9,876.50");
    let decimals = parsed["parsed_decimals"]
        .as_array()
        .expect("parsed_decimals");
    assert_eq!(decimals[0]["assetsTotamt"], "1234567");
    assert_eq!(decimals[0]["thstrmNtpfAmount"], "-9876.50");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f17_05_leading_zeros_preserved_as_strings() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/comma_and_leading_zeros_finance.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "financeCompSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let first = &parsed["items"][0];
    assert_eq!(first["jurirno"], "0012345678901");
    assert_eq!(first["bizrno"], "0012345678");
    assert_eq!(first["caplAmount"], "00012345");
}

// ============================================================================
// F18: 4-Way Response & Error Classification
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f18_01_normal_result_code_00_with_items() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["items"].as_array().unwrap().len(), 2);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f18_02_normal_empty_total_count_0_is_exit_0() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/empty_normal_totalCount_0.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success(), "empty result must succeed");
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["items"].as_array().unwrap().len(), 0);
    assert_eq!(parsed["reported_total_count"], 0);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f18_03_http_401_missing_key_classified() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_401_missing_key.txt");
    let mock = MockServer::start(move |_| MockResponse::text_status(401, body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("401"),
        "stderr missing 401 classification: {stderr}"
    );
    assert!(
        !stderr.contains("403"),
        "401 misclassified as 403: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f18_04_http_403_gateway_code_30_classified() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_status(403, body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("403") || stderr.contains("30") || stderr.contains("SERVICE_KEY"),
        "stderr missing 403/30 classification: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f18_05_service_error_99_classified() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/service_error_99_unknown.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("99"),
        "stderr missing service resultCode 99: {stderr}"
    );
}

// ============================================================================
// F19: Pagination, FetchBudget, Rate Limit & Freshness
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f19_01_all_pages_traversal_page_1_and_2() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let mock = MockServer::start(move |req| match query_param(req, "pageNo") {
        Some("1") => MockResponse::xml(p1.clone()),
        Some("2") => MockResponse::xml(p2.clone()),
        other => MockResponse::text_status(400, format!("bad pageNo: {other:?}").into_bytes()),
    });

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--all-pages",
            "--num-of-rows",
            "2",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["items"].as_array().unwrap().len(), 3);
    let reqs = mock.recorded();
    assert_eq!(reqs.len(), 2);
    assert_eq!(query_param(&reqs[0], "pageNo"), Some("1"));
    assert_eq!(query_param(&reqs[1], "pageNo"), Some("2"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f19_02_total_count_3_matches_zero_warnings() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let mock = MockServer::start(move |req| match query_param(req, "pageNo") {
        Some("1") => MockResponse::xml(p1.clone()),
        Some("2") => MockResponse::xml(p2.clone()),
        _ => MockResponse::text_status(400, b"bad page".to_vec()),
    });

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--all-pages=true",
            "--num-of-rows",
            "2",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["reported_total_count"], 3);
    assert_eq!(parsed["items"].as_array().unwrap().len(), 3);
    assert_eq!(parsed["warnings"].as_array().unwrap().len(), 0);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f19_03_within_budget_max_pages_5_requests_10() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let mock = MockServer::start(move |req| match query_param(req, "pageNo") {
        Some("1") => MockResponse::xml(p1.clone()),
        Some("2") => MockResponse::xml(p2.clone()),
        _ => MockResponse::text_status(400, b"bad page".to_vec()),
    });

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--all-pages",
            "--num-of-rows",
            "2",
            "--max-pages",
            "5",
            "--max-requests",
            "10",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["pages_fetched"], 2);
    assert_eq!(mock.recorded().len(), 2);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f19_04_rate_limit_spacing_between_pages() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let mock = MockServer::start(move |req| match query_param(req, "pageNo") {
        Some("1") => MockResponse::xml(p1.clone()),
        Some("2") => MockResponse::xml(p2.clone()),
        _ => MockResponse::text_status(400, b"bad page".to_vec()),
    });

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--all-pages",
            "--num-of-rows",
            "2",
            "--rate-limit-per-sec",
            "5",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let reqs = mock.recorded();
    assert_eq!(reqs.len(), 2);
    let delta = reqs[1].received_at.duration_since(reqs[0].received_at);
    assert!(
        delta >= std::time::Duration::from_millis(150),
        "expected >=150ms spacing at 5 req/s, got {:?}",
        delta
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f19_05_public_ym_and_freshness_202505_published() {
    let ws = isolated_workspace();
    let ym_body = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let sttus_body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |req| match req.path.as_str() {
        "/publicYmList/publicYmListApi" => MockResponse::xml(ym_body.clone()),
        "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::xml(sttus_body.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    let out = run_cli(
        ws.path(),
        &["public-ym", "--check-ym", "202505", "--format", "json"],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert!(
        parsed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["othbcYm"] == "202505")
    );

    let out_q = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--check-freshness",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out_q.status.success());
    let q_json: Value = serde_json::from_slice(&out_q.stdout).expect("valid JSON");
    assert_eq!(q_json["items"].as_array().unwrap().len(), 2);
}

// ============================================================================
// F20: Provenance & Opt-in Raw/Derived Cache + SHA256 Manifest
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f20_01_default_run_creates_zero_cache_files() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let files = collect_files_recursive(ws.path());
    assert!(
        files.is_empty(),
        "default run must create zero files on disk, found: {:?}",
        files
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f20_02_cache_dir_raw_stores_verbatim_sha256() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let expected_sha = sha256_hex(&body);
    let body_clone = body.clone();
    let mock = MockServer::start(move |_| MockResponse::xml(body_clone.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "cache_run",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let raw_files = collect_files_recursive(&ws.path().join("cache_run").join("raw"));
    assert!(!raw_files.is_empty(), "expected raw cached file");
    let raw_bytes = std::fs::read(&raw_files[0]).expect("read raw cache file");
    assert_eq!(raw_bytes, body);
    assert_eq!(sha256_hex(&raw_bytes), expected_sha);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f20_03_cache_dir_derived_stores_separate_json() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "cache_run",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let derived_files = collect_files_recursive(&ws.path().join("cache_run").join("derived"));
    assert!(!derived_files.is_empty(), "expected derived cached file");
    let derived_bytes = std::fs::read(&derived_files[0]).expect("read derived file");
    let derived_json: Value = serde_json::from_slice(&derived_bytes).expect("derived must be JSON");
    assert!(derived_json.is_object());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f20_04_cache_dir_manifest_jsonl_fields_and_redaction() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let expected_sha = sha256_hex(&body);
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "cache_run",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let entries = read_manifest_lines(&ws.path().join("cache_run"));
    assert!(!entries.is_empty());
    let entry = &entries[0];
    assert_eq!(entry["sha256"], expected_sha);
    assert!(entry["fetched_at_utc"].as_str().unwrap_or("").contains('T'));
    assert_eq!(entry["page_no"], 1);
    assert_eq!(entry["http_status"], 200);
    let redacted_url = entry["redacted_url"].as_str().unwrap_or("");
    assert!(
        redacted_url.contains("[REDACTED]"),
        "expected [REDACTED] in redacted_url, got: {entry}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f20_05_env_egroup_cache_dir_writes_artifacts() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ("EGROUP_CACHE_DIR", "cache_env"),
        ],
    );
    assert!(out.status.success());
    let cache_root = ws.path().join("cache_env");
    assert!(cache_root.join("manifest.jsonl").is_file());
    assert!(!collect_files_recursive(&cache_root.join("raw")).is_empty());
    assert!(!collect_files_recursive(&cache_root.join("derived")).is_empty());
}

// ============================================================================
// F21: DART Normalized jurirno Join Engine (Offline)
// ============================================================================

#[test]
fn t1_f21_01_join_dart_matched_exact_leading_zero() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "0012345678901")
        .expect("0012345678901 row");
    assert_eq!(row["status"], "MatchedExact");
    assert_eq!(row["ftc_name"], "(주)합성알파");
    assert_eq!(row["matched_dart_records"][0]["corp_code"], "00000001");
}

#[test]
fn t1_f21_02_join_dart_normalizes_hyphen_preserves_empty_stock_code() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "9900000000005")
        .expect("9900000000005 row");
    assert_eq!(row["status"], "MatchedExact");
    assert_eq!(row["matched_dart_records"][0]["corp_code"], "00000006");
    assert_eq!(row["matched_dart_records"][0]["stock_code"], "");
}

#[test]
fn t1_f21_03_join_dart_matched_renamed() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "9900000000002")
        .expect("9900000000002 row");
    assert_eq!(row["status"], "MatchedRenamed");
    assert_eq!(row["ftc_name"], "(주)합성베타구명");
    assert_eq!(
        row["matched_dart_records"][0]["corp_name"],
        "(주)합성베타신명"
    );
}

#[test]
fn t1_f21_04_join_dart_preserves_string_identifiers() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "0012345678901")
        .unwrap();
    assert_eq!(row["ftc_bizrno"], "0012345678");
    assert_eq!(row["matched_dart_records"][0]["corp_code"], "00000001");
    assert_eq!(row["matched_dart_records"][0]["stock_code"], "000101");
}

#[test]
fn t1_f21_05_join_dart_full_5_row_batch_all_4_statuses() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(report["total_ftc_records"], 5);
    assert_eq!(report["matched_exact_count"], 2);
    assert_eq!(report["matched_renamed_count"], 1);
    assert_eq!(report["ambiguous_duplicate_count"], 1);
    assert_eq!(report["unmatched_count"], 1);
}

// ============================================================================
// F22: Opt-in OpenDART Client
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f22_01_lookup_dart_company_and_crtfc_key() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/company_exact_00000001.json");
    let mock = MockServer::start(move |_| MockResponse::json(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "lookup-dart",
            "company",
            "--corp-code",
            "00000001",
            "--format",
            "json",
        ],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_DART_KEY]);
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["companies"][0]["corp_name"], "(주)합성알파");
    assert_eq!(parsed["companies"][0]["jurir_no"], "0012345678901");
    let reqs = mock.recorded();
    assert_eq!(reqs.len(), 1);
    assert_eq!(query_param(&reqs[0], "crtfc_key"), Some(DUMMY_DART_KEY));
    assert_eq!(query_param(&reqs[0], "corp_code"), Some("00000001"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f22_02_lookup_dart_corp_code_zip_9_entries() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/corp_code_valid.zip");
    let mock = MockServer::start(move |_| MockResponse::zip(body.clone()));

    let out = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code", "--format", "json"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_DART_KEY]);
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["total_count"], 9);
    let entries = parsed["entries"].as_array().expect("entries array");
    assert_eq!(entries.len(), 9);
    assert!(entries[0].get("corp_code").is_some());
    assert!(entries[0].get("corp_name").is_some());
    assert!(entries[0].get("corp_eng_name").is_some());
    assert!(entries[0].get("jurir_no").is_none());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f22_03_lookup_dart_primary_key_redacted() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/company_exact_00000001.json");
    let mock = MockServer::start(move |_| MockResponse::json(body.clone()));

    let out = run_cli(
        ws.path(),
        &["lookup-dart", "company", "--corp-code", "00000001"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    assert_zero_secret_leaks_output(&out, &[DUMMY_DART_KEY]);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f22_04_lookup_dart_fallback_opendart_api_key() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/company_exact_00000001.json");
    let mock = MockServer::start(move |_| MockResponse::json(body.clone()));

    let out = run_cli(
        ws.path(),
        &["lookup-dart", "company", "--corp-code", "00000001"],
        &[
            ("OPENDART_API_KEY", DUMMY_DART_FALLBACK),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    assert_zero_secret_leaks_output(&out, &[DUMMY_DART_FALLBACK]);
    assert_eq!(
        query_param(&mock.recorded()[0], "crtfc_key"),
        Some(DUMMY_DART_FALLBACK)
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f22_05_lookup_dart_feeds_downstream_join_dart() {
    let ws = isolated_workspace();
    let company_body = read_fixture_bytes("dart/company_exact_00000001.json");
    let mock = MockServer::start(move |_| MockResponse::json(company_body.clone()));
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );

    let lookup_out = run_cli(
        ws.path(),
        &[
            "lookup-dart",
            "company",
            "--corp-code",
            "00000001",
            "--format",
            "json",
            "--output",
            "inputs/dart_looked_up.json",
        ],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(lookup_out.status.success());

    let join_out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart_looked_up.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(join_out.status.success());
    let report: Value = serde_json::from_slice(&join_out.stdout).expect("valid join JSON");
    assert_eq!(report["matched_exact_count"], 1);
    assert_eq!(
        report["rows"][0]["matched_dart_records"][0]["corp_code"],
        "00000001"
    );
}

// ============================================================================
// F23: CLI Subcommands & JSON/JSONL/CSV Formatters
// ============================================================================

#[test]
fn t1_f23_01_operations_json_offline_16_ops() {
    let ws = isolated_workspace();
    let out = run_cli(ws.path(), &["operations", "--format", "json"], &[]);
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid operations JSON");
    assert_eq!(parsed["count"], 16);
    let ops = parsed["operations"].as_array().expect("operations array");
    assert_eq!(ops.len(), 16);
    assert!(
        ops.iter()
            .any(|o| o["operation_path"] == "holdingProgCompStusListApi"
                && o["data_id"] == "15091909")
    );
    assert!(
        ops.iter()
            .any(|o| o["operation_path"] == "innerQotaEqltrmCmprUnityListApi"
                && o["data_id"] == "15093666")
    );
    assert!(ops.iter().any(
        |o| o["operation_path"] == "innerQotaEqltrmCmprAssetsListApi" && o["data_id"] == "15093666"
    ));
    assert!(
        ops.iter()
            .any(|o| o["operation_path"] == "typeOfBusinessCompSttusListApi"
                && o["availability_cutoff"] == "202305")
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f23_02_public_ym_json_with_provenance() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &["public-ym", "--format", "json"],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["provenance"]["data_id"], "15091910");
    assert_eq!(parsed["items"][0]["jobSeCode"], "0001");
    assert_eq!(parsed["items"][0]["othbcYm"], "202505");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f23_03_query_json_object_with_provenance_and_items() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert!(parsed.get("provenance").is_some());
    assert!(parsed["items"].is_array());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f23_04_query_jsonl_valid_lines() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "jsonl",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("utf8");
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 3);
    for l in lines {
        let _: Value = serde_json::from_str(l).expect("valid jsonl line");
    }
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f23_05_query_csv_quotes_commas_intact() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/03_appnGroupAssetsList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupAssetsListApi",
            "--presentn-year",
            "202505",
            "--format",
            "csv",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let raw_csv = String::from_utf8(out.stdout.clone()).expect("utf8");
    assert!(raw_csv.contains("\"1,234,567\""));
    let mut rdr = csv::Reader::from_reader(out.stdout.as_slice());
    let headers = rdr.headers().expect("headers").clone();
    let idx = headers.iter().position(|h| h == "assetsTotamt").unwrap();
    let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
    assert_eq!(&rows[0][idx], "1,234,567");
}

// ============================================================================
// F24: Read-Only Stdio MCP Server (rmcp 3.12.0)
// ============================================================================

#[test]
fn t1_f24_01_mcp_initialize_and_initialized() {
    let ws = isolated_workspace();
    let mut session = McpSession::spawn(ws.path(), &[]);
    let init = session.initialize_and_confirm();
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert_eq!(init["result"]["serverInfo"]["name"], "korea-egroup-mcp");
    let (status, lines, _) = session.finish(&[]);
    assert!(status.success());
    assert!(!lines.is_empty());
}

#[test]
fn t1_f24_02_mcp_tools_list_5_readonly_tools() {
    let ws = isolated_workspace();
    let mut session = McpSession::spawn(ws.path(), &[]);
    session.initialize_and_confirm();

    let resp = session.request("tools/list", None);
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 5);
    let expected = [
        "egroup_list_operations",
        "egroup_get_public_ym",
        "egroup_query",
        "egroup_join_dart",
        "egroup_lookup_opendart",
    ];
    for name in expected {
        let tool = tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"));
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["destructiveHint"], false);
    }

    let (status, _, _) = session.finish(&[]);
    assert!(status.success());
}

#[test]
fn t1_f24_03_mcp_call_list_operations() {
    let ws = isolated_workspace();
    let mut session = McpSession::spawn(ws.path(), &[]);
    session.initialize_and_confirm();

    let resp = session.call_tool("egroup_list_operations", json!({}));
    let payload = tool_result_json(&resp);
    assert_eq!(payload["count"], 16);
    assert_eq!(payload["operations"].as_array().unwrap().len(), 16);

    let (status, _, _) = session.finish(&[]);
    assert!(status.success());
}

#[test]
fn t1_f24_04_mcp_call_join_dart() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let mut session = McpSession::spawn(ws.path(), &[]);
    session.initialize_and_confirm();

    let resp = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftc_path": "inputs/ftc.xml",
            "dart_path": "inputs/dart.json"
        }),
    );
    let report = tool_result_json(&resp);
    assert_eq!(report["matched_exact_count"], 2);
    assert_eq!(report["matched_renamed_count"], 1);

    let (status, _, _) = session.finish(&[]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f24_05_mcp_sequential_multi_call_and_eof() {
    let ws = isolated_workspace();
    let ym_body = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let sttus_body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |req| match req.path.as_str() {
        "/publicYmList/publicYmListApi" => MockResponse::xml(ym_body.clone()),
        "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::xml(sttus_body.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    session.initialize_and_confirm();

    let r1 = session.call_tool("egroup_get_public_ym", json!({}));
    assert_eq!(r1["id"], 2);
    let p1 = tool_result_json(&r1);
    assert_eq!(p1["items"][0]["othbcYm"], "202505");

    let r2 = session.call_tool(
        "egroup_query",
        json!({"operation": "appnGroupSttusListApi", "presentn_year": "202505"}),
    );
    assert_eq!(r2["id"], 3);
    let p2 = tool_result_json(&r2);
    assert_eq!(p2["items"][0]["unityGrupCode"], "K9000001");

    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

// ============================================================================
// F25: Security, Secret Redaction, Path Traversal & Network Isolation
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f25_01_primary_key_zero_leak_stdout_stderr() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f25_02_fallback_data_go_kr_key_redacted() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("DATA_GO_KR_API_KEY", DUMMY_FTC_FALLBACK),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_FALLBACK]);
    assert_eq!(
        query_param(&mock.recorded()[0], "ServiceKey"),
        Some(DUMMY_FTC_FALLBACK)
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f25_03_special_char_key_zero_double_encoding_and_zero_leak() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_status(403, body.clone()));

    for (idx, (key, expected_wire_token)) in [
        (DUMMY_FTC_SPECIAL, None),
        (DUMMY_FTC_SPECIAL_PCT, Some(DUMMY_FTC_SPECIAL_PCT)),
        (DUMMY_FTC_PCT, Some(DUMMY_FTC_PCT)),
    ]
    .into_iter()
    .enumerate()
    {
        let out = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", key),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(!out.status.success(), "case {idx} must fail on HTTP 403");
        assert_zero_secret_leaks_output(&out, all_dummy_secrets());
        let reqs = mock.recorded();
        assert_eq!(reqs.len(), idx + 1);
        let raw_q = &reqs[idx].raw_query;
        assert!(raw_q.contains("ServiceKey="), "raw_query: {raw_q}");
        if let Some(tok) = expected_wire_token {
            let expected = format!("ServiceKey={tok}");
            assert!(
                raw_q.contains(&expected),
                "expected exact non-double-encoded '{expected}' in raw_query: {raw_q}"
            );
        }
        for bad in [
            "%252B", "%252F", "%253D", "%255F", "%252b", "%252f", "%253d", "%255f",
        ] {
            assert!(
                !raw_q.contains(bad),
                "double encoding '{bad}' found in raw_query: {raw_q}"
            );
        }
    }
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f25_04_valid_relative_descendant_cache_dir_accepted() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "derived/sample_cache",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    assert!(
        ws.path()
            .join("derived/sample_cache/manifest.jsonl")
            .is_file()
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t1_f25_05_loopback_127_0_0_1_accepted_under_test_loopback() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));
    assert!(mock.base_url.starts_with("http://127.0.0.1:"));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let reqs = mock.recorded();
    assert_eq!(reqs.len(), 1);
    assert!(
        reqs[0]
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("host") && v.starts_with("127.0.0.1:")),
        "expected Host 127.0.0.1 header in {:?}",
        reqs[0].headers
    );
}
