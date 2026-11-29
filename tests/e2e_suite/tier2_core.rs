use crate::harness::{
    DUMMY_FTC_KEY, McpSession, assert_zero_secret_leaks_output, isolated_workspace, run_cli,
    stage_corpcode_xml_from_zip, stage_fixture, tool_result_json,
};
use serde_json::{Value, json};

#[cfg(feature = "test-loopback")]
use crate::harness::loopback::{
    MockResponse, MockServer, bind_closed_port, collect_files_recursive, read_manifest_lines,
};
#[cfg(feature = "test-loopback")]
use crate::harness::{
    DUMMY_DART_KEY, DUMMY_FTC_SPECIAL, all_dummy_secrets, read_fixture_bytes, tool_error_payload,
};

// ============================================================================
// F17: XML Edge & Error Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f17_01_euc_kr_corrupt_bytes_rejected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/euc_kr_corrupt_bytes.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_euc_kr(body.clone()));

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
    assert!(!out.status.success());
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f17_02_malformed_unclosed_xml_rejected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/malformed_unclosed_xml.xml");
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
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f17_03_non_numeric_na_dash_empty_and_extra_tag() {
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
    let second = &parsed["items"][1];
    assert_eq!(second["assetsTotamt"], "N/A");
    assert_eq!(second["thstrmNtpfAmount"], "-");
    assert_eq!(second["caplTotamt"], "");
    assert_eq!(second["syntheticExtraTag"], "ignored-or-preserved-extra");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f17_04_oversized_xml_exceeds_max_response_bytes() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/oversized_xml_2mb.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--max-response-bytes",
            "65536",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("65536")
            || stderr.to_ascii_lowercase().contains("large")
            || stderr.to_ascii_lowercase().contains("size"),
        "expected size limit diagnostic in stderr: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f17_05_http_200_html_error_page_rejected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_200_html_error_page.html");
    let mock = MockServer::start(move |_| MockResponse::html(200, body.clone()));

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
    assert!(!out.status.success());
    assert!(!out.stderr.is_empty());
}

// ============================================================================
// F18: Error Classification Edge Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f18_01_http_401_distinct_from_403() {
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
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("401"));
    assert!(!stderr.contains("403"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f18_02_http_400_gateway_reason_code_12() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_400_url_exception_wrong_sttus_12.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_status(400, body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "holdingProgCompStusListApi",
            "--presentn-ym",
            "202412",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("NO_OPENAPI_SERVICE_ERROR") || stderr.contains("12"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f18_03_gateway_reason_code_22_daily_quota() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/gateway_error_22_rate_limit.xml");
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
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("22"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f18_04_gateway_reason_code_23_per_sec_quota() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/gateway_error_23_per_sec_limit.xml");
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
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("23"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f18_05_http_200_html_disguised_ok_rejected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_200_html_error_page.html");
    let mock = MockServer::start(move |_| MockResponse::html(200, body.clone()));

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
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
}

// ============================================================================
// F19: Pagination Anomalies, Budget & Cutoff
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f19_01_total_count_mismatch_detected() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_total_count_mismatch.xml");
    let mock = MockServer::start_sequence(vec![MockResponse::xml(p1), MockResponse::xml(p2)]);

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
    assert!(
        !out.status.success(),
        "expected non-zero exit on totalCount mismatch"
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("totalcount") && stderr.contains("mismatch"),
        "expected totalCount mismatch diagnostic in stderr, got: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f19_02_duplicate_page_items_detected_no_infinite_loop() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_duplicate_items.xml");
    let mock = MockServer::start_sequence(vec![
        MockResponse::xml(p1),
        MockResponse::xml(p2.clone()),
        MockResponse::xml(p2),
    ]);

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
    assert!(mock.recorded().len() <= 2);
    assert!(
        !out.status.success(),
        "expected non-zero exit on duplicate page items"
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("duplicate"),
        "expected duplicate diagnostic in stderr, got: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f19_03_truncated_zero_items_page_detected() {
    let ws = isolated_workspace();
    let p1_raw = String::from_utf8(read_fixture_bytes("ftc/edge/page_1_of_2.xml")).expect("utf8");
    assert!(
        p1_raw.contains("<totalCount>3</totalCount>"),
        "expected page_1_of_2.xml totalCount=3"
    );
    let p1 = p1_raw
        .replace("<totalCount>3</totalCount>", "<totalCount>4</totalCount>")
        .into_bytes();
    let p2 = read_fixture_bytes("ftc/edge/page_2_truncated_zero_items.xml");
    let mock = MockServer::start_sequence(vec![MockResponse::xml(p1), MockResponse::xml(p2)]);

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
    assert!(
        !out.status.success(),
        "expected non-zero exit on truncated zero-item page"
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("truncated") && stderr.contains("0 items"),
        "expected truncated 0 items diagnostic in stderr, got: {stderr}"
    );
    assert!(
        !stderr.contains("mismatch"),
        "must reach truncated 0-item branch instead of totalCount mismatch, got: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f19_04_max_pages_1_budget_exceeded() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let mock = MockServer::start_sequence(vec![MockResponse::xml(p1), MockResponse::xml(p2)]);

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
            "1",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().len() <= 1);
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f19_05_15091902_post_202305_cutoff_warning() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/15091902_post_202305_empty.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "typeOfBusinessCompSttusListApi",
            "--presentn-year",
            "202405",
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
    assert_eq!(parsed["items"].as_array().unwrap().len(), 0);
    assert!(
        parsed["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("202305"))
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("202305"));
}

// ============================================================================
// F20: Cache Security & Isolation Edge Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f20_01_manifest_jsonl_zero_raw_or_encoded_key_leaks() {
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
            ("EGROUP_API_KEY", DUMMY_FTC_SPECIAL),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let entries = read_manifest_lines(&ws.path().join("cache_run"));
    assert!(!entries.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f20_02_cache_dir_traversal_blocked_preflight() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));

    for bad_dir in ["../outside", "sub/../../escape"] {
        let out = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--cache-dir",
                bad_dir,
            ],
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(!out.status.success(), "{bad_dir} must be rejected");
        assert!(!out.stderr.is_empty());
    }
    assert!(mock.recorded().is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f20_03_http_403_does_not_pollute_derived_cache() {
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
            "--cache-dir",
            "cache_run",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    let derived = collect_files_recursive(&ws.path().join("cache_run").join("derived"));
    assert!(
        derived.is_empty(),
        "derived cache polluted on HTTP 403: {:?}",
        derived
    );
    let manifest_path = ws.path().join("cache_run").join("manifest.jsonl");
    if manifest_path.exists() {
        let _ = read_manifest_lines(&ws.path().join("cache_run"));
    }
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f20_04_raw_xml_and_derived_json_strictly_separated() {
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
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());

    let raw_files = collect_files_recursive(&ws.path().join("cache_run").join("raw"));
    assert!(!raw_files.is_empty());
    for f in raw_files {
        let content = std::fs::read_to_string(&f).expect("utf8 raw");
        assert!(
            content.trim_start().starts_with('<'),
            "raw file not XML: {}",
            f.display()
        );
    }

    let derived_files = collect_files_recursive(&ws.path().join("cache_run").join("derived"));
    assert!(!derived_files.is_empty());
    for f in derived_files {
        let content = std::fs::read(&f).expect("read derived");
        let _: Value = serde_json::from_slice(&content).expect("derived file must be valid JSON");
    }
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f20_05_env_cache_dir_external_system_path_blocked_preflight() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));

    #[cfg(windows)]
    let external_paths = [r"C:\Windows\System32\config", r"C:\outside_root"];
    #[cfg(unix)]
    let external_paths = ["/etc/passwd", "/outside_root"];

    for ext in external_paths {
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
                ("EGROUP_CACHE_DIR", ext),
            ],
        );
        assert!(
            !out.status.success(),
            "external path {ext} must fail pre-flight"
        );
        assert!(!out.stderr.is_empty());
    }
    assert!(mock.recorded().is_empty());
}

// ============================================================================
// F21: DART Join Edge Cases (Offline)
// ============================================================================

#[test]
fn t2_f21_01_same_name_trap_must_remain_unmatched() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(
        ws.path(),
        "dart/company_same_name_trap_00000005.json",
        "inputs/dart_trap.json",
    );

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart_trap.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(report["matched_exact_count"], 0);
    assert_eq!(report["matched_renamed_count"], 0);
    let trap_row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["ftc_name"] == "(주)동명이인함정")
        .unwrap();
    assert_eq!(trap_row["status"], "Unmatched");
}

#[test]
fn t2_f21_02_ambiguous_duplicate_lists_both_dart_records() {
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
    let dup = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "9900000000003")
        .unwrap();
    assert_eq!(dup["status"], "AmbiguousDuplicate");
    let matched = dup["matched_dart_records"].as_array().unwrap();
    assert_eq!(matched.len(), 2);
    assert_eq!(matched[0]["corp_code"], "00000003");
    assert_eq!(matched[1]["corp_code"], "00000004");
}

#[test]
fn t2_f21_03_invalid_dart_jurir_cases_flagged_never_matched() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(
        ws.path(),
        "dart/company_invalid_jurir_cases.json",
        "inputs/dart_invalid.json",
    );

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart_invalid.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(report["matched_exact_count"], 0);
    assert_eq!(report["matched_renamed_count"], 0);
    assert_eq!(report["unmatched_count"], 5);
    assert_eq!(report["invalid_dart_jurir_count"], 2);
}

#[test]
fn t2_f21_04_malformed_ftc_jurirno_flagged_without_false_join() {
    let ws = isolated_workspace();
    let bad_ftc = json!([
        {"jurirno": "ABC-INVALID", "entrprsNm": "(주)무효법인번호", "bizrno": "9900000090"}
    ]);
    std::fs::create_dir_all(ws.path().join("inputs")).unwrap();
    std::fs::write(
        ws.path().join("inputs/bad_ftc.json"),
        serde_json::to_vec(&bad_ftc).unwrap(),
    )
    .unwrap();
    stage_fixture(
        ws.path(),
        "dart/company_invalid_jurir_cases.json",
        "inputs/dart_invalid.json",
    );

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/bad_ftc.json",
            "--dart-input",
            "inputs/dart_invalid.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(report["matched_exact_count"], 0);
    assert_eq!(report["rows"][0]["status"], "Unmatched");
    assert!(!report["rows"][0]["note"].as_str().unwrap_or("").is_empty());
}

#[test]
fn t2_f21_05_rejects_corpcode_xml_never_assumes_jurir_no() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_corpcode_xml_from_zip(ws.path(), "dart/corp_code_valid.zip", "inputs/CORPCODE.xml");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/CORPCODE.xml",
        ],
        &[],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("CORPCODE") || stderr.contains("jurir_no"),
        "expected CORPCODE/jurir_no rejection in stderr: {stderr}"
    );
}

// ============================================================================
// F22: OpenDART Security & Error Edge Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f22_01_corp_code_http_200_xml_error_100_detected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/corp_code_error_status_100.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("100"));
    assert_zero_secret_leaks_output(&out, &[DUMMY_DART_KEY]);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f22_02_corp_code_corrupt_not_zip_rejected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/corp_code_corrupt_not_zip.bin");
    let mock = MockServer::start(move |_| MockResponse::zip(body.clone()));

    let out = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.to_ascii_lowercase().contains("zip") || stderr.contains("PK"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f22_03_corp_code_bomb_high_ratio_rejected() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/corp_code_bomb_high_ratio.zip");
    let mock = MockServer::start(move |_| MockResponse::zip(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "lookup-dart",
            "corp-code",
            "--max-zip-uncompressed-bytes",
            "65536",
        ],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f22_04_corp_code_multi_entry_and_zip_slip_rejected() {
    let ws = isolated_workspace();
    let multi = read_fixture_bytes("dart/corp_code_bomb_multi_entry.zip");
    let slip = read_fixture_bytes("dart/corp_code_traversal_entry.zip");

    let mock_multi = MockServer::start(move |_| MockResponse::zip(multi.clone()));
    let out_multi_4 = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code", "--max-zip-entries", "4"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock_multi.base_url),
        ],
    );
    assert!(!out_multi_4.status.success());

    let out_multi_default = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock_multi.base_url),
        ],
    );
    assert!(!out_multi_default.status.success());

    let mock_slip = MockServer::start(move |_| MockResponse::zip(slip.clone()));
    let out_slip = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock_slip.base_url),
        ],
    );
    assert!(!out_slip.status.success());
    assert!(!out_slip.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f22_05_lookup_dart_missing_key_and_json_013_100() {
    let ws = isolated_workspace();
    let e013 = read_fixture_bytes("dart/opendart_error_013_nodata.json");
    let e100 = read_fixture_bytes("dart/opendart_error_100_invalid_field.json");
    let mock = MockServer::start_sequence(vec![MockResponse::json(e013), MockResponse::json(e100)]);

    let out_nokey = run_cli(
        ws.path(),
        &["lookup-dart", "company", "--corp-code", "00000001"],
        &[("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url)],
    );
    assert!(!out_nokey.status.success());
    assert!(mock.recorded().is_empty());

    for expected_code in ["013", "100"] {
        let out = run_cli(
            ws.path(),
            &["lookup-dart", "company", "--corp-code", "00000001"],
            &[
                ("DART_API_KEY", DUMMY_DART_KEY),
                ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
            ],
        );
        assert!(!out.status.success());
        assert_zero_secret_leaks_output(&out, &[DUMMY_DART_KEY]);
        assert!(String::from_utf8_lossy(&out.stderr).contains(expected_code));
    }
}

// ============================================================================
// F23: CLI & Formatter Edge Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f23_01_unknown_operation_rejected_0_requests() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));

    let out = run_cli(
        ws.path(),
        &["query", "unknownNonExistentApi"],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f23_02_csv_formula_injection_neutralized_and_quoted() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("security/csv_formula_injection_affi.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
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
    let mut rdr = csv::Reader::from_reader(out.stdout.as_slice());
    let headers = rdr.headers().expect("csv headers").clone();
    let col = |name: &str| headers.iter().position(|h| h == name).unwrap();
    let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.expect("csv row")).collect();
    assert_eq!(rows.len(), 2);

    assert_eq!(&rows[0][col("unityGrupNm")], "'-2+3");
    assert_eq!(&rows[0][col("entrprsNm")], "'=CMD('calc')");
    assert_eq!(&rows[0][col("rprsntvNm")], "'+1+1");
    assert_eq!(&rows[0][col("indutyNm")], "'@SUM(A1:A2)");
    assert_eq!(&rows[0][col("ordtmEmplyCo")], "'\t=1+1");
    assert_eq!(&rows[1][col("unityGrupNm")], "합성,테스트 \"인용\" 그룹");
    assert!(rows[1][col("entrprsNm")].starts_with("'\n=HYPERLINK"));
}

#[test]
fn t2_f23_03_cli_api_key_flag_rejected_and_redacted() {
    let ws = isolated_workspace();
    let out = run_cli(
        ws.path(),
        &["query", "publicYmListApi", "--api-key", DUMMY_FTC_KEY],
        &[],
    );
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
}

#[test]
fn t2_f23_04_join_dart_missing_input_file_diagnostic() {
    let ws = isolated_workspace();
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "nonexistent_file_12345.json",
            "--dart-input",
            "inputs/dart.json",
        ],
        &[],
    );
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f23_05_empty_jsonl_valid_provenance_stream() {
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
    assert_eq!(lines.len(), 1);
    let parsed: Value = serde_json::from_str(lines[0]).expect("valid provenance line");
    assert_eq!(parsed["record_type"], "provenance");
}

// ============================================================================
// F24: MCP Protocol & Error Edge Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f24_01_mcp_invalid_presentn_year_bad_stays_alive() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    session.initialize_and_confirm();

    let bad = session.call_tool(
        "egroup_query",
        json!({"operation": "appnGroupSttusListApi", "presentnYear": "BAD"}),
    );
    let is_rpc_err = bad
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(Value::as_i64)
        == Some(-32602);
    let is_tool_err = bad
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Value::as_bool)
        == Some(true);
    assert!(
        is_rpc_err || is_tool_err,
        "expected -32602 or isError=true, got {bad}"
    );
    assert!(mock.recorded().is_empty());

    let follow_up = session.call_tool("egroup_list_operations", json!({}));
    assert_eq!(tool_result_json(&follow_up)["count"], 16);
    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

#[test]
fn t2_f24_02_mcp_nonexistent_tool_stays_alive() {
    let ws = isolated_workspace();
    let mut session = McpSession::spawn(ws.path(), &[]);
    session.initialize_and_confirm();

    let resp = session.call_tool("egroup_write_something", json!({}));
    let is_rpc_err = resp.get("error").is_some();
    let is_tool_err = resp
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Value::as_bool)
        == Some(true);
    assert!(
        is_rpc_err || is_tool_err,
        "expected error for unknown tool, got {resp}"
    );

    let follow_up = session.call_tool("egroup_list_operations", json!({}));
    assert_eq!(tool_result_json(&follow_up)["count"], 16);
    let (status, _, _) = session.finish(&[]);
    assert!(status.success());
}

#[test]
fn t2_f24_03_mcp_malformed_json_recovers_pure_stdout() {
    let ws = isolated_workspace();
    let mut session = McpSession::spawn(ws.path(), &[]);
    session.initialize_and_confirm();

    session.send_raw_line("{bad json");
    let resp = session.request("tools/list", None);
    let tools = resp["result"]["tools"]
        .as_array()
        .expect("tools list recovered");
    assert_eq!(tools.len(), 5);

    let (status, _, _) = session.finish(&[]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f24_04_mcp_http_403_is_error_zero_leak() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_status(403, body.clone()));

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    session.initialize_and_confirm();

    let resp = session.call_tool(
        "egroup_query",
        json!({"operation": "appnGroupSttusListApi", "presentn_year": "202505"}),
    );
    let err_payload = tool_error_payload(&resp);
    let err_msg = err_payload["error"].as_str().unwrap_or("");
    assert!(err_msg.contains("403") || err_payload["error_kind"] == "http_auth_denied");

    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

#[test]
fn t2_f24_05_mcp_pre_init_tools_call_with_rust_log_debug() {
    let ws = isolated_workspace();
    let mut session = McpSession::spawn(ws.path(), &[("RUST_LOG", "debug")]);

    let resp = session.request_with_id(
        1,
        "tools/call",
        Some(json!({"name": "egroup_list_operations", "arguments": {}})),
    );
    assert_eq!(resp["error"]["code"], -32602);

    let (status, stdout_lines, _stderr) = session.finish(&[]);
    assert!(!status.success());
    assert!(!stdout_lines.is_empty());
}

// ============================================================================
// F25: Security, Redirect Trap, Network & Path Traversal Edge Cases
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f25_01_missing_api_key_fails_0_requests() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
        ],
        &[("EGROUP_TEST_FTC_BASE_URL", &mock.base_url)],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
    assert!(!out.stderr.is_empty());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f25_02_redirect_301_302_307_308_trap_0_requests() {
    let ws = isolated_workspace();
    let trap = MockServer::start(|_| MockResponse::text_status(200, b"TRAP HIT".to_vec()));

    for code in [301u16, 302, 307, 308] {
        let loc = format!("{}/exfiltrate?serviceKey=leaked", trap.base_url);
        let primary = MockServer::start(move |_| MockResponse::redirect(code, loc.clone()));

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
                ("EGROUP_TEST_FTC_BASE_URL", &primary.base_url),
            ],
        );
        assert!(!out.status.success(), "HTTP {code} redirect must fail");
        assert!(!out.stderr.is_empty());
    }
    assert!(trap.recorded().is_empty(), "redirect trap was hit!");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f25_03_disallowed_http_and_https_hosts_rejected() {
    let ws = isolated_workspace();
    for bad_url in [
        "http://evil.example.invalid",
        "https://evil.example.invalid",
    ] {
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
                ("EGROUP_TEST_FTC_BASE_URL", bad_url),
            ],
        );
        assert!(!out.status.success(), "{bad_url} must be rejected");
        assert!(!out.stderr.is_empty());
        assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    }
}

#[cfg(feature = "test-loopback")]
#[test]
fn t2_f25_04_closed_loopback_port_redacts_secret_in_network_error() {
    let ws = isolated_workspace();
    let port = bind_closed_port();
    let closed_url = format!("http://127.0.0.1:{port}");

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_SPECIAL),
            ("EGROUP_TEST_FTC_BASE_URL", &closed_url),
        ],
    );
    assert!(!out.status.success());
    assert_zero_secret_leaks_output(&out, all_dummy_secrets());
    assert!(!out.stderr.is_empty());
}

#[test]
fn t2_f25_05_path_traversal_and_external_paths_rejected_preflight() {
    let ws = isolated_workspace();
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    #[cfg(windows)]
    let bad_targets = [
        "../outside",
        r"..\outside",
        "sub/../../escape.json",
        r"C:\outside_root",
        r"C:\Windows\System32\config",
    ];
    #[cfg(unix)]
    let bad_targets = [
        "../outside",
        "sub/../../escape.json",
        "/etc/passwd",
        "/outside_root",
    ];

    for bad in bad_targets {
        let out_ftc = run_cli(
            ws.path(),
            &[
                "join-dart",
                "--ftc-input",
                bad,
                "--dart-input",
                "inputs/dart.json",
            ],
            &[],
        );
        assert!(!out_ftc.status.success(), "ftc-input {bad} must fail");
        assert!(!out_ftc.stderr.is_empty());

        let out_out = run_cli(
            ws.path(),
            &[
                "join-dart",
                "--ftc-input",
                "inputs/ftc.xml",
                "--dart-input",
                "inputs/dart.json",
                "--output",
                bad,
            ],
            &[],
        );
        assert!(!out_out.status.success(), "output {bad} must fail");
        assert!(!out_out.stderr.is_empty());
    }
}
