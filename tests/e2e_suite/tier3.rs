use crate::harness::{McpSession, isolated_workspace, stage_fixture, tool_result_json};
use serde_json::json;

#[cfg(feature = "test-loopback")]
use crate::harness::loopback::{
    MockResponse, MockServer, collect_files_recursive, query_param, read_manifest_lines, sha256_hex,
};
#[cfg(feature = "test-loopback")]
use crate::harness::{
    DUMMY_DART_KEY, DUMMY_FTC_KEY, DUMMY_FTC_SPECIAL, all_dummy_secrets,
    assert_zero_secret_leaks_output, read_fixture_bytes, run_cli, tool_error_payload,
};
#[cfg(feature = "test-loopback")]
use serde_json::Value;

#[cfg(feature = "test-loopback")]
#[test]
fn t3_01_public_ym_and_freshness_202505() {
    let ws = isolated_workspace();
    let ym_body = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(ym_body.clone()));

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
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_02_holding_prog_exception_1_vs_400_12() {
    let ws = isolated_workspace();
    let ok_body = read_fixture_bytes("ftc/flat/16_holdingProgCompStusList.xml");
    let err_400 = read_fixture_bytes("ftc/errors/http_400_url_exception_wrong_sttus_12.xml");
    let mock_ok = MockServer::start(move |_| MockResponse::xml(ok_body.clone()));
    let mock_400 = MockServer::start(move |_| MockResponse::xml_status(400, err_400.clone()));

    let out_ok = run_cli(
        ws.path(),
        &[
            "query",
            "holdingProgCompStusListApi",
            "--presentn-ym",
            "202412",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock_ok.base_url),
        ],
    );
    assert!(out_ok.status.success());
    assert_eq!(
        mock_ok.recorded()[0].path,
        "/holdingProgCompSttusList/holdingProgCompStusListApi"
    );

    let out_400 = run_cli(
        ws.path(),
        &[
            "query",
            "holdingProgCompStusListApi",
            "--presentn-ym",
            "202412",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock_400.base_url),
        ],
    );
    assert!(!out_400.status.success());
    let stderr = String::from_utf8_lossy(&out_400.stderr);
    assert!(stderr.contains("NO_OPENAPI_SERVICE_ERROR") || stderr.contains("12"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_03_inner_unity_exception_2a_and_cache_manifest() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/13_innerQotaEqltrmCmprUnityList.xml");
    let expected_sha = sha256_hex(&body);
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "innerQotaEqltrmCmprUnityListApi",
            "--unity-grup-code",
            "K9000001",
            "--cache-dir",
            "cache_t3_03",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    let req = &mock.recorded()[0];
    assert_eq!(
        req.path,
        "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi"
    );
    assert!(req.raw_query.contains("serviceKey="));

    let cache_dir = ws.path().join("cache_t3_03");
    assert!(!collect_files_recursive(&cache_dir.join("raw")).is_empty());
    assert!(!collect_files_recursive(&cache_dir.join("derived")).is_empty());
    let manifest = read_manifest_lines(&cache_dir);
    assert_eq!(manifest[0]["sha256"], expected_sha);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_04_inner_assets_exception_2b_and_unit_preservation() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/14_innerQotaEqltrmCmprAssetsList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "innerQotaEqltrmCmprAssetsListApi",
            "--presentn-ym",
            "202409",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out.status.success());
    assert_eq!(
        mock.recorded()[0].path,
        "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi"
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["items"][0]["prvYearCaplAmount"], "1,449,820");
    assert!(
        parsed["provenance"]["unit_note"]
            .as_str()
            .unwrap_or("")
            .contains("백만원")
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_05_appn_assets_csv_quoting_and_10_eokwon_provenance() {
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
    let raw = String::from_utf8(out.stdout.clone()).expect("utf8");
    assert!(raw.contains("\"1,234,567\""));
    let mut rdr = csv::Reader::from_reader(out.stdout.as_slice());
    let headers = rdr.headers().unwrap().clone();
    let unit_idx = headers.iter().position(|h| h == "_unit_note").unwrap();
    let row = rdr.records().next().unwrap().unwrap();
    assert!(row[unit_idx].contains("10억원"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_06_affiliation_query_then_join_dart_renamed() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/05_affiliationCompSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));
    stage_fixture(
        ws.path(),
        "dart/company_renamed_00000002.json",
        "inputs/renamed.json",
    );

    let q_out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
            "--output",
            "inputs/ftc_affi.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(q_out.status.success());

    let j_out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_affi.json",
            "--dart-input",
            "inputs/renamed.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j_out.status.success());
    let report: Value = serde_json::from_slice(&j_out.stdout).expect("valid JSON");
    assert_eq!(report["matched_renamed_count"], 1);
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "9900000000002")
        .unwrap();
    assert_eq!(row["status"], "MatchedRenamed");
    assert_eq!(row["ftc_name"], "(주)합성베타구명");
    assert_eq!(
        row["matched_dart_records"][0]["corp_name"],
        "(주)합성베타신명"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_07_appn_affi_query_then_join_dart_same_name_trap() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/04_appnGroupAffiList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));
    stage_fixture(
        ws.path(),
        "dart/company_same_name_trap_00000005.json",
        "inputs/trap.json",
    );

    let q_out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupAffiListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
            "--output",
            "inputs/ftc_04.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(q_out.status.success());

    let j_out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_04.json",
            "--dart-input",
            "inputs/trap.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j_out.status.success());
    let report: Value = serde_json::from_slice(&j_out.stdout).expect("valid JSON");
    assert_eq!(report["matched_exact_count"], 0);
    assert_eq!(report["matched_renamed_count"], 0);
    assert!(
        report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "Unmatched")
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_08_lookup_dart_company_into_join_dart_exact() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/company_exact_00000001.json");
    let mock = MockServer::start(move |_| MockResponse::json(body.clone()));
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );

    let l_out = run_cli(
        ws.path(),
        &[
            "lookup-dart",
            "company",
            "--corp-code",
            "00000001",
            "--format",
            "json",
            "--output",
            "inputs/looked_up.json",
        ],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(l_out.status.success());

    let j_out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/looked_up.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j_out.status.success());
    let report: Value = serde_json::from_slice(&j_out.stdout).expect("valid JSON");
    assert_eq!(report["matched_exact_count"], 1);
    assert_eq!(report["rows"][0]["normalized_jurirno"], "0012345678901");
    assert_eq!(
        report["rows"][0]["matched_dart_records"][0]["corp_code"],
        "00000001"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_09_lookup_dart_zip_bomb_with_dart_key_zero_leak() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("dart/corp_code_bomb_high_ratio.zip");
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
    assert_zero_secret_leaks_output(&out, &[DUMMY_DART_KEY]);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_10_type_of_business_post_202305_freshness_caveat() {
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
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_11_ty_assets_cp949_and_utf8_15_fields_preserved() {
    let ws = isolated_workspace();
    let cp949_body = read_fixture_bytes("ftc/edge/euc_kr_cp949_tyAssetsRentDelngDtlsList.xml");
    let utf8_body = read_fixture_bytes("ftc/flat/10_tyAssetsRentDelngDtlsList.xml");
    let mock = MockServer::start_sequence(vec![
        MockResponse::xml_euc_kr(cp949_body),
        MockResponse::xml(utf8_body),
    ]);

    for _ in 0..2 {
        let out = run_cli(
            ws.path(),
            &[
                "query",
                "tyAssetsRentDelngDtlsListApi",
                "--pd-begin-presentn-ym",
                "20250101",
                "--pd-end-presentn-ym",
                "20250228",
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
        let items = parsed["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["entrprsNm"], "(주)합성신규편입");
        assert_eq!(items[1]["entrprsNm"], "(주)가상계열제외");
        assert_eq!(items[0].as_object().unwrap().len(), 15);
    }
    assert!(
        mock.recorded()
            .iter()
            .all(|r| r.raw_query.contains("serviceKey="))
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_12_finance_multi_page_aggregation_service_key() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/finance_page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/finance_page_2_of_2.xml");
    let mock = MockServer::start_sequence(vec![MockResponse::xml(p1), MockResponse::xml(p2)]);

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "financeCompSttusListApi",
            "--presentn-year",
            "202505",
            "--all-pages",
            "--num-of-rows",
            "2",
            "--max-pages",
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
    assert!(
        mock.recorded()
            .iter()
            .all(|r| r.raw_query.contains("ServiceKey="))
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_13_mcp_executive_comp_query_stdout_purity() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/07_executiveCompSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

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
        json!({"operation": "executiveCompSttusListApi", "presentn_year": "202505"}),
    );
    let payload = tool_result_json(&resp);
    assert_eq!(payload["items"][0]["exctvNm"], "홍길동테스트");
    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_14_stockholder_jsonl_preserves_commas() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/08_stockholderCompSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "stockholderCompSttusListApi",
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
    let lines: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["record_type"], "provenance");
    assert_eq!(lines[1]["item"]["posesnStockCo"], "1,000,000");
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_15_mcp_grup_rotat_with_rust_log_trace_stderr_only() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/11_grupRotatInvstmntList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ("RUST_LOG", "trace"),
        ],
    );
    session.initialize_and_confirm();
    let resp = session.call_tool(
        "egroup_query",
        json!({"operation": "grupRotatInvstmntListApi", "presentn_ym": "202409"}),
    );
    let payload = tool_result_json(&resp);
    assert_eq!(payload["items"][0]["rotatInvstmntLoopCo"], "2");
    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_16_sll_inner_qota_preserves_1_449_820_and_unit() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/12_sllInnerQotaList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "sllInnerQotaListApi",
            "--presentn-ym",
            "202409",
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
    assert_eq!(parsed["items"][0]["prvYearCaplAmount"], "1,449,820");
    assert!(
        parsed["provenance"]["unit_note"]
            .as_str()
            .unwrap_or("")
            .contains("백만원")
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_17_holding_gen_fin_then_join_dart() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/15_holdingGenFinCompSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));
    stage_fixture(
        ws.path(),
        "dart/companies_holding_bundle.json",
        "inputs/holding.json",
    );

    let q_out = run_cli(
        ws.path(),
        &[
            "query",
            "holdingGenFinCompSttusListApi",
            "--presentn-ym",
            "202412",
            "--format",
            "json",
            "--output",
            "inputs/ftc_15.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(q_out.status.success());

    let j_out = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_15.json",
            "--dart-input",
            "inputs/holding.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j_out.status.success());
    let report: Value = serde_json::from_slice(&j_out.stdout).expect("valid JSON");
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["normalized_jurirno"] == "9900000000010")
        .unwrap();
    assert_eq!(row["matched_dart_records"][0]["corp_code"], "00000010");
    assert_eq!(
        row["matched_dart_records"][0]["corp_name"],
        "(주)가상홀딩스"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_18_appn_sttus_with_env_egroup_cache_dir_sha256() {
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
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ("EGROUP_CACHE_DIR", "cache_t3_18"),
        ],
    );
    assert!(out.status.success());
    let cache_dir = ws.path().join("cache_t3_18");
    assert!(!collect_files_recursive(&cache_dir.join("raw")).is_empty());
    assert!(!collect_files_recursive(&cache_dir.join("derived")).is_empty());
    let manifest = read_manifest_lines(&cache_dir);
    assert_eq!(manifest[0]["sha256"], expected_sha);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_19_mcp_http_403_vs_normal_total_count_0() {
    let ws = isolated_workspace();
    let err_403 = read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml");
    let empty_0 = read_fixture_bytes("ftc/errors/empty_normal_totalCount_0.xml");
    let mock = MockServer::start_sequence(vec![
        MockResponse::xml_status(403, err_403),
        MockResponse::xml(empty_0),
    ]);

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    session.initialize_and_confirm();

    let r_403 = session.call_tool(
        "egroup_query",
        json!({"operation": "appnGroupSttusListApi", "presentn_year": "202505"}),
    );
    let _ = tool_error_payload(&r_403);

    let r_ok = session.call_tool(
        "egroup_query",
        json!({"operation": "appnGroupSttusListApi", "presentn_year": "202505"}),
    );
    let ok_payload = tool_result_json(&r_ok);
    assert_eq!(ok_payload["items"].as_array().unwrap().len(), 0);

    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_20_duplicate_page_anomaly_with_special_key_zero_leak() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2 = read_fixture_bytes("ftc/edge/page_2_duplicate_items.xml");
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
            ("EGROUP_API_KEY", DUMMY_FTC_SPECIAL),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, all_dummy_secrets());
    assert!(
        !out.status.success(),
        "expected non-zero exit on duplicate page anomaly"
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("duplicate"),
        "expected duplicate anomaly diagnostic in stderr, got: {stderr}"
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_21_cache_traversal_blocked_vs_valid_manifest_redaction() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out_bad = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "../outside",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out_bad.status.success());
    assert!(mock.recorded().is_empty());

    let out_ok = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "cache_valid",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_SPECIAL),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out_ok.status.success());
    let manifest = read_manifest_lines(&ws.path().join("cache_valid"));
    assert!(
        manifest[0]["redacted_url"]
            .as_str()
            .unwrap()
            .contains("[REDACTED]")
    );
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_22_csv_formula_injection_and_api_key_flag_rejection() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("security/csv_formula_injection_affi.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out_key_flag = run_cli(
        ws.path(),
        &["query", "publicYmListApi", "--api-key", DUMMY_FTC_KEY],
        &[("EGROUP_TEST_FTC_BASE_URL", &mock.base_url)],
    );
    assert!(!out_key_flag.status.success());
    assert_zero_secret_leaks_output(&out_key_flag, &[DUMMY_FTC_KEY]);
    assert!(mock.recorded().is_empty());

    let out_csv = run_cli(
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
    assert!(out_csv.status.success());
    let mut rdr = csv::Reader::from_reader(out_csv.stdout.as_slice());
    let headers = rdr.headers().unwrap().clone();
    let col = headers.iter().position(|h| h == "entrprsNm").unwrap();
    let row0 = rdr.records().next().unwrap().unwrap();
    assert_eq!(&row0[col], "'=CMD('calc')");
}

#[test]
fn t3_23_mcp_join_dart_traversal_rejected_stays_healthy() {
    let ws = isolated_workspace();
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let mut session = McpSession::spawn(ws.path(), &[]);
    session.initialize_and_confirm();

    let resp = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftc_path": "../outside",
            "dart_path": "inputs/dart.json"
        }),
    );
    assert_eq!(resp["result"]["isError"], true);

    let follow_up = session.call_tool("egroup_list_operations", json!({}));
    assert_eq!(tool_result_json(&follow_up)["count"], 16);

    let (status, _, _) = session.finish(&[]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_24_mcp_get_public_ym_camel_case_job_se_code_0003() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    session.initialize_and_confirm();

    let resp = session.call_tool("egroup_get_public_ym", json!({"jobSeCode": "0003"}));
    let payload = tool_result_json(&resp);
    assert!(
        payload["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["othbcYm"] == "202412")
    );
    assert_eq!(query_param(&mock.recorded()[0], "jobSeCode"), Some("0003"));

    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

#[cfg(feature = "test-loopback")]
#[test]
fn t3_25_mcp_holding_prog_url_exception_1_pure_stdout() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/16_holdingProgCompStusList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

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
        json!({"operation": "holdingProgCompStusListApi", "presentn_ym": "202412"}),
    );
    let payload = tool_result_json(&resp);
    assert_eq!(payload["items"][0]["cdpnyQotaRate"], "51.25");

    let req = &mock.recorded()[0];
    assert_eq!(
        req.path,
        "/holdingProgCompSttusList/holdingProgCompStusListApi"
    );
    assert!(req.raw_query.contains("serviceKey="));

    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}
