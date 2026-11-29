#![cfg(feature = "test-loopback")]

use crate::harness::loopback::{
    MockResponse, MockServer, collect_files_recursive, query_param, read_manifest_lines, sha256_hex,
};
use crate::harness::{
    DUMMY_DART_FALLBACK, DUMMY_DART_KEY, DUMMY_FTC_FALLBACK, DUMMY_FTC_KEY, DUMMY_FTC_PCT,
    DUMMY_FTC_SPECIAL, DUMMY_FTC_SPECIAL_PCT, McpSession, all_dummy_secrets,
    assert_zero_secret_leaks_output, isolated_workspace, read_fixture_bytes, run_cli,
    stage_fixture, tool_result_json,
};
use serde_json::{Value, json};

#[test]
fn t4_01_annual_designated_group_snapshot_pipeline() {
    let ws = isolated_workspace();
    let f01 = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let f02 = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let f03 = read_fixture_bytes("ftc/flat/03_appnGroupAssetsList.xml");
    let f03_sha = sha256_hex(&f03);

    let mock = MockServer::start(move |req| match req.path.as_str() {
        "/publicYmList/publicYmListApi" => MockResponse::xml(f01.clone()),
        "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::xml(f02.clone()),
        "/appnGroupAssetsList/appnGroupAssetsListApi" => MockResponse::xml(f03.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    let r1 = run_cli(
        ws.path(),
        &["public-ym", "--format", "json"],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(r1.status.success());

    let r2 = run_cli(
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
    assert!(r2.status.success());

    let r3 = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupAssetsListApi",
            "--presentn-year",
            "202505",
            "--format",
            "csv",
            "--cache-dir",
            "cache_t4_01",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(r3.status.success());
    assert_zero_secret_leaks_output(&r3, &[DUMMY_FTC_KEY]);

    let mut rdr = csv::Reader::from_reader(r3.stdout.as_slice());
    let headers = rdr.headers().unwrap().clone();
    let assets_col = headers.iter().position(|h| h == "assetsTotamt").unwrap();
    let unit_col = headers.iter().position(|h| h == "_unit_note").unwrap();
    let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
    assert_eq!(&rows[0][assets_col], "1,234,567");
    assert!(rows[0][unit_col].contains("10억원"));

    let cache_dir = ws.path().join("cache_t4_01");
    assert!(!collect_files_recursive(&cache_dir.join("raw")).is_empty());
    assert!(!collect_files_recursive(&cache_dir.join("derived")).is_empty());
    let manifest = read_manifest_lines(&cache_dir);
    assert_eq!(manifest[0]["sha256"], f03_sha);
}

#[test]
fn t4_02_affiliate_roster_plus_dart_join_audit_pipeline() {
    let ws = isolated_workspace();
    let f04 = read_fixture_bytes("ftc/flat/04_appnGroupAffiList.xml");
    let f05 = read_fixture_bytes("ftc/flat/05_affiliationCompSttusList.xml");
    let mock = MockServer::start(move |req| match req.path.as_str() {
        "/appnGroupAffiList/appnGroupAffiListApi" => MockResponse::xml(f04.clone()),
        "/affiliationCompSttusList/affiliationCompSttusListApi" => MockResponse::xml(f05.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });
    stage_fixture(
        ws.path(),
        "dart/companies_bundle.json",
        "inputs/bundle.json",
    );

    let r04 = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupAffiListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
            "--output",
            "inputs/affi_04.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(r04.status.success());

    let r05 = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--format",
            "json",
            "--output",
            "inputs/affi_05.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(r05.status.success());

    let j04 = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/affi_04.json",
            "--dart-input",
            "inputs/bundle.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j04.status.success());

    let j05 = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/affi_05.json",
            "--dart-input",
            "inputs/bundle.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j05.status.success());
    let rep: Value = serde_json::from_slice(&j05.stdout).expect("valid join JSON");
    assert_eq!(rep["matched_exact_count"], 2);
    assert_eq!(rep["matched_renamed_count"], 1);
    assert_eq!(rep["ambiguous_duplicate_count"], 1);
    assert_eq!(rep["unmatched_count"], 1);
}

#[test]
fn t4_03_holding_company_hierarchy_plus_opendart_lookup() {
    let ws = isolated_workspace();
    let zip_bytes = read_fixture_bytes("dart/corp_code_valid.zip");
    let holding_bundle: Vec<Value> =
        serde_json::from_slice(&read_fixture_bytes("dart/companies_holding_bundle.json")).unwrap();
    let f15 = read_fixture_bytes("ftc/flat/15_holdingGenFinCompSttusList.xml");
    let f16 = read_fixture_bytes("ftc/flat/16_holdingProgCompStusList.xml");

    let dart_mock = MockServer::start(move |req| match req.path.as_str() {
        "/corpCode.xml" => MockResponse::zip(zip_bytes.clone()),
        "/company.json" => {
            let code = query_param(req, "corp_code").unwrap_or("");
            if let Some(found) = holding_bundle.iter().find(|c| c["corp_code"] == code) {
                MockResponse::json(serde_json::to_vec(found).unwrap())
            } else {
                MockResponse::text_status(404, b"not found".to_vec())
            }
        }
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    let ftc_mock = MockServer::start(move |req| match req.path.as_str() {
        "/holdingGenFinCompSttusList/holdingGenFinCompSttusListApi" => {
            MockResponse::xml(f15.clone())
        }
        "/holdingProgCompSttusList/holdingProgCompStusListApi" => MockResponse::xml(f16.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    let corp_out = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code", "--format", "json"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &dart_mock.base_url),
        ],
    );
    assert!(corp_out.status.success());
    let corp_json: Value = serde_json::from_slice(&corp_out.stdout).unwrap();
    assert_eq!(corp_json["total_count"], 9);

    let mut companies = Vec::new();
    for code in ["00000010", "00000011", "00000012"] {
        let c_out = run_cli(
            ws.path(),
            &[
                "lookup-dart",
                "company",
                "--corp-code",
                code,
                "--format",
                "json",
            ],
            &[
                ("DART_API_KEY", DUMMY_DART_KEY),
                ("EGROUP_TEST_OPENDART_BASE_URL", &dart_mock.base_url),
            ],
        );
        assert!(c_out.status.success());
        let parsed: Value = serde_json::from_slice(&c_out.stdout).unwrap();
        companies.push(parsed["companies"][0].clone());
    }
    std::fs::create_dir_all(ws.path().join("inputs")).unwrap();
    std::fs::write(
        ws.path().join("inputs/holding_dart.json"),
        serde_json::to_vec(&companies).unwrap(),
    )
    .unwrap();

    let r15 = run_cli(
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
            ("EGROUP_TEST_FTC_BASE_URL", &ftc_mock.base_url),
        ],
    );
    assert!(r15.status.success());

    let r16 = run_cli(
        ws.path(),
        &[
            "query",
            "holdingProgCompStusListApi",
            "--presentn-ym",
            "202412",
            "--format",
            "json",
            "--output",
            "inputs/ftc_16.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &ftc_mock.base_url),
        ],
    );
    assert!(r16.status.success());
    assert!(
        ftc_mock
            .recorded()
            .iter()
            .any(|r| r.path == "/holdingProgCompSttusList/holdingProgCompStusListApi")
    );

    let j15 = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_15.json",
            "--dart-input",
            "inputs/holding_dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j15.status.success());
    let rep15: Value = serde_json::from_slice(&j15.stdout).unwrap();
    assert!(
        rep15["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["matched_dart_records"][0]["corp_code"] == "00000010")
    );

    // Join holdingProgCompStusListApi records (both cdpnyJurirno / jurirno)
    let j16 = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_16.json",
            "--dart-input",
            "inputs/holding_dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(j16.status.success());
    let rep16: Value = serde_json::from_slice(&j16.stdout).unwrap();
    let matched_codes: Vec<&str> = rep16["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["matched_dart_records"][0]["corp_code"].as_str())
        .collect();
    assert!(
        matched_codes.contains(&"00000011") || matched_codes.contains(&"00000010"),
        "expected holding/sub match in {:?}",
        rep16
    );
}

#[test]
fn t4_04_ownership_and_circular_shareholding_jsonl_pipeline() {
    let ws = isolated_workspace();
    let f11 = read_fixture_bytes("ftc/flat/11_grupRotatInvstmntList.xml");
    let f12 = read_fixture_bytes("ftc/flat/12_sllInnerQotaList.xml");
    let f13 = read_fixture_bytes("ftc/flat/13_innerQotaEqltrmCmprUnityList.xml");
    let f14 = read_fixture_bytes("ftc/flat/14_innerQotaEqltrmCmprAssetsList.xml");

    let mock = MockServer::start(move |req| match req.path.as_str() {
        "/grupRotatInvstmntList/grupRotatInvstmntListApi" => MockResponse::xml(f11.clone()),
        "/sllInnerQotaList/sllInnerQotaListApi" => MockResponse::xml(f12.clone()),
        "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi" => {
            MockResponse::xml(f13.clone())
        }
        "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi" => {
            MockResponse::xml(f14.clone())
        }
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    type JsonlCase<'a> = (&'a [&'a str], Option<(&'a str, &'a str)>);
    let cases: [JsonlCase<'_>; 4] = [
        (
            &[
                "query",
                "grupRotatInvstmntListApi",
                "--presentn-ym",
                "202409",
                "--format",
                "jsonl",
            ],
            None,
        ),
        (
            &[
                "query",
                "sllInnerQotaListApi",
                "--presentn-ym",
                "202409",
                "--format",
                "jsonl",
            ],
            Some(("prvYearCaplAmount", "1,449,820")),
        ),
        (
            &[
                "query",
                "innerQotaEqltrmCmprUnityListApi",
                "--unity-grup-code",
                "K9000001",
                "--format",
                "jsonl",
            ],
            Some(("caplAmount", "1,520,100")),
        ),
        (
            &[
                "query",
                "innerQotaEqltrmCmprAssetsListApi",
                "--presentn-ym",
                "202409",
                "--format",
                "jsonl",
            ],
            Some(("curYearCaplAmount", "1,520,100")),
        ),
    ];

    for (args, expected) in cases {
        let out = run_cli(
            ws.path(),
            args,
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[0]["record_type"], "provenance");
        if let Some((field, val)) = expected {
            assert!(
                lines[0]["provenance"]["unit_note"]
                    .as_str()
                    .unwrap_or("")
                    .contains("백만원")
            );
            assert!(lines[1..].iter().any(|l| l["item"][field] == val));
        }
    }
}

#[test]
fn t4_05_multi_page_euc_kr_and_financial_ingestion() {
    let ws = isolated_workspace();
    let f02_cp949 = read_fixture_bytes("ftc/edge/euc_kr_cp949_appnGroupSttusList.xml");
    let f05_p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let f05_p2 = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let f06_p1 = read_fixture_bytes("ftc/edge/finance_page_1_of_2.xml");
    let f06_p2 = read_fixture_bytes("ftc/edge/finance_page_2_of_2.xml");
    let f07 = read_fixture_bytes("ftc/flat/07_executiveCompSttusList.xml");
    let f08 = read_fixture_bytes("ftc/flat/08_stockholderCompSttusList.xml");

    let mock =
        MockServer::start(
            move |req| match (req.path.as_str(), query_param(req, "pageNo")) {
                ("/appnGroupSttusList/appnGroupSttusListApi", _) => {
                    MockResponse::xml_euc_kr(f02_cp949.clone())
                }
                ("/affiliationCompSttusList/affiliationCompSttusListApi", Some("1")) => {
                    MockResponse::xml(f05_p1.clone())
                }
                ("/affiliationCompSttusList/affiliationCompSttusListApi", Some("2")) => {
                    MockResponse::xml(f05_p2.clone())
                }
                ("/financeCompSttusList/financeCompSttusListApi", Some("1")) => {
                    MockResponse::xml(f06_p1.clone())
                }
                ("/financeCompSttusList/financeCompSttusListApi", Some("2")) => {
                    MockResponse::xml(f06_p2.clone())
                }
                ("/executiveCompSttusList/executiveCompSttusListApi", _) => {
                    MockResponse::xml(f07.clone())
                }
                ("/stockholderCompSttusList/stockholderCompSttusListApi", _) => {
                    MockResponse::xml(f08.clone())
                }
                _ => MockResponse::text_status(404, b"not found".to_vec()),
            },
        );

    let r02 = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "cache_t4_05",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(r02.status.success());
    let j02: Value = serde_json::from_slice(&r02.stdout).unwrap();
    assert_eq!(j02["items"][0]["unityGrupNm"], "합성테스트그룹");

    for op in ["affiliationCompSttusListApi", "financeCompSttusListApi"] {
        let r = run_cli(
            ws.path(),
            &[
                "query",
                op,
                "--presentn-year",
                "202505",
                "--all-pages",
                "--num-of-rows",
                "2",
                "--max-pages",
                "5",
                "--max-requests",
                "5",
                "--rate-limit-per-sec",
                "20",
                "--cache-dir",
                "cache_t4_05",
                "--format",
                "json",
            ],
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(r.status.success());
        let j: Value = serde_json::from_slice(&r.stdout).unwrap();
        assert_eq!(j["reported_total_count"], 3);
        assert_eq!(j["items"].as_array().unwrap().len(), 3);
    }

    for op in ["executiveCompSttusListApi", "stockholderCompSttusListApi"] {
        let r = run_cli(
            ws.path(),
            &[
                "query",
                op,
                "--presentn-year",
                "202505",
                "--cache-dir",
                "cache_t4_05",
                "--format",
                "json",
            ],
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(r.status.success());
    }

    let manifest = read_manifest_lines(&ws.path().join("cache_t4_05"));
    assert!(manifest.len() >= 7);
}

#[test]
fn t4_06_full_agy_stdio_mcp_session_all_5_tools() {
    let ws = isolated_workspace();
    let f01 = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let f02 = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let f16 = read_fixture_bytes("ftc/flat/16_holdingProgCompStusList.xml");
    let dart_c1 = read_fixture_bytes("dart/company_exact_00000001.json");

    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc_05.xml",
    );
    stage_fixture(
        ws.path(),
        "dart/companies_bundle.json",
        "inputs/dart_bundle.json",
    );

    let ftc_mock = MockServer::start(move |req| match req.path.as_str() {
        "/publicYmList/publicYmListApi" => MockResponse::xml(f01.clone()),
        "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::xml(f02.clone()),
        "/holdingProgCompSttusList/holdingProgCompStusListApi" => MockResponse::xml(f16.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });
    let dart_mock = MockServer::start(move |_| MockResponse::json(dart_c1.clone()));

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &ftc_mock.base_url),
            ("EGROUP_TEST_OPENDART_BASE_URL", &dart_mock.base_url),
        ],
    );
    session.initialize_and_confirm();

    let list_resp = session.request("tools/list", None);
    let tools = list_resp["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );

    let r1 = session.call_tool("egroup_list_operations", json!({}));
    assert_eq!(tool_result_json(&r1)["count"], 16);

    let r2 = session.call_tool("egroup_get_public_ym", json!({}));
    assert_eq!(tool_result_json(&r2)["items"][0]["othbcYm"], "202505");

    let r3 = session.call_tool(
        "egroup_query",
        json!({"operation": "appnGroupSttusListApi", "presentn_year": "202505"}),
    );
    assert_eq!(
        tool_result_json(&r3)["items"][0]["unityGrupCode"],
        "K9000001"
    );

    let r4 = session.call_tool(
        "egroup_query",
        json!({"operation": "holdingProgCompStusListApi", "presentn_ym": "202412"}),
    );
    assert_eq!(tool_result_json(&r4)["items"][0]["cdpnyQotaRate"], "51.25");

    let r5 = session.call_tool(
        "egroup_join_dart",
        json!({"ftc_path": "inputs/ftc_05.xml", "dart_path": "inputs/dart_bundle.json"}),
    );
    assert_eq!(tool_result_json(&r5)["matched_exact_count"], 2);

    let r6 = session.call_tool(
        "egroup_lookup_opendart",
        json!({"mode": "company", "corp_code": "00000001"}),
    );
    assert_eq!(
        tool_result_json(&r6)["companies"][0]["corp_code"],
        "00000001"
    );

    let (status, _, _) = session.finish(&[DUMMY_FTC_KEY, DUMMY_DART_KEY]);
    assert!(status.success());
}

#[test]
fn t4_07_error_recovery_and_classification_sequence() {
    let ws = isolated_workspace();
    let e401 = read_fixture_bytes("ftc/errors/http_401_missing_key.txt");
    let e403 = read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml");
    let e22 = read_fixture_bytes("ftc/errors/gateway_error_22_rate_limit.xml");
    let empty0 = read_fixture_bytes("ftc/errors/empty_normal_totalCount_0.xml");
    let cutoff = read_fixture_bytes("ftc/errors/15091902_post_202305_empty.xml");

    let mock = MockServer::start_sequence(vec![
        MockResponse::text_status(401, e401),
        MockResponse::xml_status(403, e403),
        MockResponse::xml(e22),
        MockResponse::xml(empty0),
        MockResponse::xml(cutoff),
    ]);

    let r1 = run_cli(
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
    assert!(!r1.status.success());
    assert!(String::from_utf8_lossy(&r1.stderr).contains("401"));

    let r2 = run_cli(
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
    assert!(!r2.status.success());
    let s2 = String::from_utf8_lossy(&r2.stderr);
    assert!(s2.contains("403") || s2.contains("30"));

    let r3 = run_cli(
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
    assert!(!r3.status.success());
    assert!(String::from_utf8_lossy(&r3.stderr).contains("22"));

    let r4 = run_cli(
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
    assert!(r4.status.success());
    let j4: Value = serde_json::from_slice(&r4.stdout).unwrap();
    assert_eq!(j4["items"].as_array().unwrap().len(), 0);

    let r5 = run_cli(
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
    assert!(r5.status.success());
    let j5: Value = serde_json::from_slice(&r5.stdout).unwrap();
    assert_eq!(j5["items"].as_array().unwrap().len(), 0);
    assert!(
        j5["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("202305"))
    );
}

#[test]
fn t4_08_monthly_affiliation_changelog_and_formula_safe_csv() {
    let ws = isolated_workspace();
    let f10 = read_fixture_bytes("ftc/flat/10_tyAssetsRentDelngDtlsList.xml");
    let formula_affi = read_fixture_bytes("security/csv_formula_injection_affi.xml");
    stage_fixture(
        ws.path(),
        "dart/companies_bundle.json",
        "inputs/bundle.json",
    );

    let mock = MockServer::start(move |req| match req.path.as_str() {
        "/tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi" => MockResponse::xml(f10.clone()),
        "/affiliationCompSttusList/affiliationCompSttusListApi" => {
            MockResponse::xml(formula_affi.clone())
        }
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    let q10 = run_cli(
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
            "--output",
            "inputs/ftc_10.json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(q10.status.success());
    let ftc10: Value =
        serde_json::from_slice(&std::fs::read(ws.path().join("inputs/ftc_10.json")).unwrap())
            .unwrap();
    assert_eq!(ftc10["items"][0]["psitnCmpnyChangeSeCode"], "0001");
    assert_eq!(ftc10["items"][1]["psitnCmpnyChangeSeCode"], "0002");

    let j10 = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_10.json",
            "--dart-input",
            "inputs/bundle.json",
            "--format",
            "csv",
        ],
        &[],
    );
    assert!(j10.status.success());

    let csv_out = run_cli(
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
    assert!(csv_out.status.success());
    let mut rdr = csv::Reader::from_reader(csv_out.stdout.as_slice());
    let headers = rdr.headers().unwrap().clone();
    let col = |name: &str| headers.iter().position(|h| h == name).unwrap();
    let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.expect("csv row")).collect();
    assert_eq!(rows.len(), 2);

    assert_eq!(&rows[0][col("unityGrupNm")], "'-2+3");
    assert_eq!(&rows[0][col("entrprsNm")], "'=CMD('calc')");
    assert_eq!(&rows[0][col("rprsntvNm")], "'+1+1");
    assert_eq!(&rows[0][col("indutyNm")], "'@SUM(A1:A2)");
    assert_eq!(&rows[0][col("ordtmEmplyCo")], "'\t=1+1");
    assert_eq!(&rows[1][col("unityGrupNm")], "합성,테스트 \"인용\" 그룹");
    assert_eq!(&rows[1][col("indutyNm")], "일반, 소프트웨어");
    assert!(rows[1][col("entrprsNm")].starts_with("'\n=HYPERLINK"));
}

#[test]
fn t4_09_multi_vector_security_penetration_suite() {
    let ws = isolated_workspace();
    let f02 = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let f10 = read_fixture_bytes("ftc/flat/10_tyAssetsRentDelngDtlsList.xml");
    let ok_mock = MockServer::start(move |req| match req.path.as_str() {
        "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::xml(f02.clone()),
        "/tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi" => MockResponse::xml(f10.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });

    // Special-char & pre-percent-encoded keys: ServiceKey vs serviceKey & zero double-encoding
    for (idx, (key, expected_token)) in [
        (DUMMY_FTC_SPECIAL, None),
        (DUMMY_FTC_SPECIAL_PCT, Some(DUMMY_FTC_SPECIAL_PCT)),
        (DUMMY_FTC_PCT, Some(DUMMY_FTC_PCT)),
    ]
    .into_iter()
    .enumerate()
    {
        let r_upper = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", key),
                ("EGROUP_TEST_FTC_BASE_URL", &ok_mock.base_url),
            ],
        );
        assert!(r_upper.status.success(), "upper key case {idx} failed");
        assert_zero_secret_leaks_output(&r_upper, all_dummy_secrets());

        let r_lower = run_cli(
            ws.path(),
            &["query", "tyAssetsRentDelngDtlsListApi"],
            &[
                ("EGROUP_API_KEY", key),
                ("EGROUP_TEST_FTC_BASE_URL", &ok_mock.base_url),
            ],
        );
        assert!(r_lower.status.success(), "lower key case {idx} failed");
        assert_zero_secret_leaks_output(&r_lower, all_dummy_secrets());

        let reqs = ok_mock.recorded();
        let req_upper = &reqs[idx * 2];
        let req_lower = &reqs[idx * 2 + 1];
        assert!(req_upper.raw_query.contains("ServiceKey="));
        assert!(req_lower.raw_query.contains("serviceKey="));
        if let Some(tok) = expected_token {
            assert!(
                req_upper.raw_query.contains(&format!("ServiceKey={tok}")),
                "missing exact ServiceKey={tok} in {}",
                req_upper.raw_query
            );
            assert!(
                req_lower.raw_query.contains(&format!("serviceKey={tok}")),
                "missing exact serviceKey={tok} in {}",
                req_lower.raw_query
            );
        }
        for r in [req_upper, req_lower] {
            for dbl in [
                "%252B", "%252F", "%253D", "%255F", "%252b", "%252f", "%253d", "%255f",
            ] {
                assert!(
                    !r.raw_query.contains(dbl),
                    "double encoding '{dbl}' found in {}",
                    r.raw_query
                );
            }
        }
    }

    // Redirect trap 301/302/307/308
    let trap = MockServer::start(|_| MockResponse::text_status(200, b"TRAP".to_vec()));
    for code in [301u16, 302, 307, 308] {
        let loc = format!("{}/exfiltrate?serviceKey=leaked", trap.base_url);
        let redir = MockServer::start(move |_| MockResponse::redirect(code, loc.clone()));
        let r = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &redir.base_url),
            ],
        );
        assert!(!r.status.success());
    }
    assert!(trap.recorded().is_empty());

    // Path traversal + disallowed hosts + --api-key rejection
    #[cfg(windows)]
    let bad_paths = ["../outside", r"C:\outside_root"];
    #[cfg(unix)]
    let bad_paths = ["../outside", "/outside_root"];
    for p in bad_paths {
        let r = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--cache-dir",
                p,
            ],
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &ok_mock.base_url),
            ],
        );
        assert!(!r.status.success());
    }

    for bad_host in [
        "http://evil.example.invalid",
        "https://evil.example.invalid",
    ] {
        let r = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", bad_host),
            ],
        );
        assert!(!r.status.success());
    }

    let r_flag = run_cli(
        ws.path(),
        &["query", "publicYmListApi", "--api-key", DUMMY_FTC_KEY],
        &[],
    );
    assert!(!r_flag.status.success());
    assert_zero_secret_leaks_output(&r_flag, &[DUMMY_FTC_KEY]);
}

#[test]
fn t4_10_opendart_malicious_payload_defense_and_join() {
    let ws = isolated_workspace();
    let err_xml = read_fixture_bytes("dart/corp_code_error_status_100.xml");
    let not_zip = read_fixture_bytes("dart/corp_code_corrupt_not_zip.bin");
    let bomb = read_fixture_bytes("dart/corp_code_bomb_high_ratio.zip");
    let slip = read_fixture_bytes("dart/corp_code_traversal_entry.zip");
    let valid_zip = read_fixture_bytes("dart/corp_code_valid.zip");
    let company_json = read_fixture_bytes("dart/company_exact_00000001.json");
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );

    let mock = MockServer::start_sequence(vec![
        MockResponse::xml(err_xml),
        MockResponse::zip(not_zip),
        MockResponse::zip(bomb),
        MockResponse::zip(slip),
        MockResponse::zip(valid_zip),
        MockResponse::json(company_json),
    ]);

    for _ in 0..4 {
        let bad = run_cli(
            ws.path(),
            &["lookup-dart", "corp-code"],
            &[
                ("DART_API_KEY", DUMMY_DART_KEY),
                ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
            ],
        );
        assert!(!bad.status.success());
        assert_zero_secret_leaks_output(&bad, &[DUMMY_DART_KEY]);
    }

    let ok_zip = run_cli(
        ws.path(),
        &["lookup-dart", "corp-code", "--format", "json"],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(ok_zip.status.success());

    let ok_company = run_cli(
        ws.path(),
        &[
            "lookup-dart",
            "company",
            "--corp-code",
            "00000001",
            "--format",
            "json",
            "--output",
            "inputs/company.json",
        ],
        &[
            ("DART_API_KEY", DUMMY_DART_KEY),
            ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
        ],
    );
    assert!(ok_company.status.success());

    let join = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/company.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(join.status.success());
    let rep: Value = serde_json::from_slice(&join.stdout).unwrap();
    assert_eq!(rep["matched_exact_count"], 1);
}

#[test]
fn t4_11_pagination_anomaly_suite() {
    let ws = isolated_workspace();
    let p1 = read_fixture_bytes("ftc/edge/page_1_of_2.xml");
    let p2_ok = read_fixture_bytes("ftc/edge/page_2_of_2.xml");
    let p2_mismatch = read_fixture_bytes("ftc/edge/page_2_total_count_mismatch.xml");
    let p2_dup = read_fixture_bytes("ftc/edge/page_2_duplicate_items.xml");
    let p2_zero = read_fixture_bytes("ftc/edge/page_2_truncated_zero_items.xml");
    let p2_eof = read_fixture_bytes("ftc/edge/page_truncated_incomplete.xml");

    let clean_mock = MockServer::start_sequence(vec![
        MockResponse::xml(p1.clone()),
        MockResponse::xml(p2_ok),
    ]);
    let clean = run_cli(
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
            ("EGROUP_TEST_FTC_BASE_URL", &clean_mock.base_url),
        ],
    );
    assert!(clean.status.success());
    let clean_json: Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(clean_json["items"].as_array().unwrap().len(), 3);

    let p1_raw = String::from_utf8(p1.clone()).expect("utf8");
    assert!(p1_raw.contains("<totalCount>3</totalCount>"));
    let p1_total4 = p1_raw
        .replace("<totalCount>3</totalCount>", "<totalCount>4</totalCount>")
        .into_bytes();

    for (label, case_p1, bad_p2) in [
        ("mismatch", p1.clone(), p2_mismatch),
        ("duplicate", p1.clone(), p2_dup),
        ("truncated_zero", p1_total4, p2_zero),
        ("truncated_eof", p1, p2_eof),
    ] {
        let m =
            MockServer::start_sequence(vec![MockResponse::xml(case_p1), MockResponse::xml(bad_p2)]);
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
                ("EGROUP_TEST_FTC_BASE_URL", &m.base_url),
            ],
        );
        assert!(
            !out.status.success(),
            "expected non-zero exit for pagination anomaly case '{label}'"
        );
        let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
        match label {
            "mismatch" => assert!(
                stderr.contains("totalcount") && stderr.contains("mismatch"),
                "case '{label}' stderr: {stderr}"
            ),
            "duplicate" => assert!(
                stderr.contains("duplicate"),
                "case '{label}' stderr: {stderr}"
            ),
            "truncated_zero" => {
                assert!(
                    stderr.contains("truncated") && stderr.contains("0 items"),
                    "case '{label}' stderr: {stderr}"
                );
                assert!(
                    !stderr.contains("mismatch"),
                    "case '{label}' must not fail on totalCount mismatch: {stderr}"
                );
            }
            "truncated_eof" => assert!(
                stderr.contains("xml")
                    || stderr.contains("eof")
                    || stderr.contains("parse")
                    || stderr.contains("unclosed"),
                "case '{label}' stderr: {stderr}"
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn t4_12_conditional_omitted_fields_reconciliation() {
    let ws = isolated_workspace();
    let f03_full = read_fixture_bytes("ftc/flat/03_appnGroupAssetsList.xml");
    let f03_omit = read_fixture_bytes("ftc/edge/conditional_omitted_fields_assets.xml");
    let f05_omit = read_fixture_bytes("ftc/edge/conditional_omitted_fields_affiliation.xml");
    let f16_omit = read_fixture_bytes("ftc/edge/conditional_omitted_fields_holding_prog.xml");

    let mock = MockServer::start_sequence(vec![
        MockResponse::xml(f03_full),
        MockResponse::xml(f03_omit),
        MockResponse::xml(f05_omit),
        MockResponse::xml(f16_omit),
    ]);

    let cmds: [&[&str]; 4] = [
        &[
            "query",
            "appnGroupAssetsListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "cache_t4_12",
            "--format",
            "json",
        ],
        &[
            "query",
            "appnGroupAssetsListApi",
            "--presentn-year",
            "202505",
            "--unity-grup-code",
            "K9000001",
            "--cache-dir",
            "cache_t4_12",
            "--format",
            "json",
        ],
        &[
            "query",
            "affiliationCompSttusListApi",
            "--presentn-year",
            "202505",
            "--jurirno",
            "0012345678901",
            "--cache-dir",
            "cache_t4_12",
            "--format",
            "json",
        ],
        &[
            "query",
            "holdingProgCompStusListApi",
            "--presentn-ym",
            "202412",
            "--jurirno",
            "9900000000010",
            "--cache-dir",
            "cache_t4_12",
            "--format",
            "json",
        ],
    ];

    for (idx, args) in cmds.iter().enumerate() {
        let out = run_cli(
            ws.path(),
            args,
            &[
                ("EGROUP_API_KEY", DUMMY_FTC_KEY),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(out.status.success(), "cmd {idx} failed");
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
        if idx == 1 {
            assert!(parsed["items"][0].get("unityGrupNm").is_none());
        } else if idx == 2 {
            assert!(parsed["items"][0].get("jurirno").is_none());
        } else if idx == 3 {
            assert!(parsed["items"][0].get("fnncSeNm").is_none());
        }
    }

    let cache_dir = ws.path().join("cache_t4_12");
    assert_eq!(read_manifest_lines(&cache_dir).len(), 4);
    assert!(!collect_files_recursive(&cache_dir.join("raw")).is_empty());
    assert!(!collect_files_recursive(&cache_dir.join("derived")).is_empty());
}

#[test]
fn t4_13_dual_fallback_key_and_cache_isolation_audit() {
    let ws = isolated_workspace();
    let f01 = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
    let f02 = read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml");
    let dart_c1 = read_fixture_bytes("dart/company_exact_00000001.json");

    let ftc_mock = MockServer::start(move |req| match req.path.as_str() {
        "/publicYmList/publicYmListApi" => MockResponse::xml(f01.clone()),
        "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::xml(f02.clone()),
        _ => MockResponse::text_status(404, b"not found".to_vec()),
    });
    let dart_mock = MockServer::start(move |_| MockResponse::json(dart_c1.clone()));

    // Run 1: fallback keys, NO cache env -> 0 disk files
    let r1_ftc = run_cli(
        ws.path(),
        &["public-ym", "--format", "json"],
        &[
            ("DATA_GO_KR_API_KEY", DUMMY_FTC_FALLBACK),
            ("EGROUP_TEST_FTC_BASE_URL", &ftc_mock.base_url),
        ],
    );
    assert!(r1_ftc.status.success());
    assert_zero_secret_leaks_output(&r1_ftc, &[DUMMY_FTC_FALLBACK]);

    let r1_dart = run_cli(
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
            ("OPENDART_API_KEY", DUMMY_DART_FALLBACK),
            ("EGROUP_TEST_OPENDART_BASE_URL", &dart_mock.base_url),
        ],
    );
    assert!(r1_dart.status.success());
    assert_zero_secret_leaks_output(&r1_dart, &[DUMMY_DART_FALLBACK]);
    assert!(collect_files_recursive(ws.path()).is_empty());

    // Run 2: EGROUP_CACHE_DIR=cache_t4_13 -> raw/derived/manifest populated & redacted
    let r2 = run_cli(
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
            ("EGROUP_TEST_FTC_BASE_URL", &ftc_mock.base_url),
            ("EGROUP_CACHE_DIR", "cache_t4_13"),
        ],
    );
    assert!(r2.status.success());
    assert_zero_secret_leaks_output(&r2, &[DUMMY_FTC_FALLBACK]);
    let cache_dir = ws.path().join("cache_t4_13");
    assert!(!collect_files_recursive(&cache_dir.join("raw")).is_empty());
    assert!(!collect_files_recursive(&cache_dir.join("derived")).is_empty());
    let manifest = read_manifest_lines(&cache_dir);
    assert_eq!(manifest.len(), 1);
}
