#![cfg(feature = "test-loopback")]

use crate::harness::loopback::{MockResponse, MockServer, query_param};
use crate::harness::{
    DUMMY_FTC_KEY, McpSession, assert_zero_secret_leaks_output, isolated_workspace,
    read_fixture_bytes, run_cli, tool_result_json,
};
use serde_json::Value;

struct OpSpecCase {
    op_name: &'static str,
    data_id: &'static str,
    expected_path: &'static str,
    key_param: &'static str,
    flat_fixture: &'static str,
    wrapper_fixture: &'static str,
    cli_base_args: &'static [&'static str],
    cli_param_args: &'static [&'static str],
    expected_query_pairs: &'static [(&'static str, &'static str)],
    mcp_tool: &'static str,
    mcp_args: &'static str,
    assert_field: &'static str,
    flat_assert_val: &'static str,
    wrapper_assert_val: &'static str,
    expected_unit_substr: Option<&'static str>,
}

fn run_tier1_01_flat_cli_json(c: &OpSpecCase) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes(c.flat_fixture);
    let expected_path = c.expected_path.to_string();
    let mock = MockServer::start(move |req| {
        if req.path == expected_path {
            MockResponse::xml(body.clone())
        } else {
            MockResponse::text_status(404, format!("unexpected path: {}", req.path).into_bytes())
        }
    });

    let mut args = Vec::new();
    if c.op_name == "publicYmListApi" {
        args.push("public-ym");
    } else {
        args.push("query");
        args.push(c.op_name);
        args.extend_from_slice(c.cli_base_args);
    }
    args.extend_from_slice(&["--format", "json"]);

    let out = run_cli(
        ws.path(),
        &args,
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    assert!(
        out.status.success(),
        "{} flat json failed: {}",
        c.op_name,
        String::from_utf8_lossy(&out.stderr)
    );

    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid CLI JSON output");
    let items = parsed["items"].as_array().expect("items array");
    assert!(!items.is_empty(), "{} returned empty items", c.op_name);
    assert!(
        items
            .iter()
            .any(|it| it.get(c.assert_field).and_then(Value::as_str) == Some(c.flat_assert_val)),
        "{} missing {}={} in {:?}",
        c.op_name,
        c.assert_field,
        c.flat_assert_val,
        items
    );
    if let Some(unit) = c.expected_unit_substr {
        let note = parsed["provenance"]["unit_note"].as_str().unwrap_or("");
        assert!(
            note.contains(unit),
            "{} expected unit_note containing '{}', got '{}'",
            c.op_name,
            unit,
            note
        );
    }

    let reqs = mock.recorded();
    assert_eq!(
        reqs.len(),
        1,
        "{} expected 1 GET, got {}",
        c.op_name,
        reqs.len()
    );
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].path, c.expected_path);
}

fn run_tier1_02_wrapper_cli_json(c: &OpSpecCase) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes(c.wrapper_fixture);
    let expected_path = c.expected_path.to_string();
    let mock = MockServer::start(move |req| {
        if req.path == expected_path {
            MockResponse::xml(body.clone())
        } else {
            MockResponse::text_status(404, b"not found".to_vec())
        }
    });

    let mut args = Vec::new();
    if c.op_name == "publicYmListApi" {
        args.push("public-ym");
    } else {
        args.push("query");
        args.push(c.op_name);
        args.extend_from_slice(c.cli_base_args);
    }
    args.extend_from_slice(&["--format", "json"]);

    let out = run_cli(
        ws.path(),
        &args,
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    assert!(
        out.status.success(),
        "{} wrapper json failed: {}",
        c.op_name,
        String::from_utf8_lossy(&out.stderr)
    );

    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid wrapper JSON output");
    assert_eq!(parsed["provenance"]["data_id"], c.data_id);
    let items = parsed["items"].as_array().expect("items array");
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .any(|it| it.get(c.assert_field).and_then(Value::as_str) == Some(c.wrapper_assert_val)),
        "{} wrapper missing {}={} in {:?}",
        c.op_name,
        c.assert_field,
        c.wrapper_assert_val,
        items
    );
    if let Some(unit) = c.expected_unit_substr {
        let note = parsed["provenance"]["unit_note"].as_str().unwrap_or("");
        assert!(note.contains(unit));
    }
}

fn run_tier1_03_wire_params_and_key_casing(c: &OpSpecCase) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes(c.flat_fixture);
    let expected_path = c.expected_path.to_string();
    let mock = MockServer::start(move |req| {
        if req.path == expected_path {
            MockResponse::xml(body.clone())
        } else {
            MockResponse::text_status(404, b"not found".to_vec())
        }
    });

    let mut args = vec!["query", c.op_name];
    args.extend_from_slice(c.cli_param_args);
    args.extend_from_slice(&["--page-no", "1", "--num-of-rows", "10", "--format", "json"]);

    let out = run_cli(
        ws.path(),
        &args,
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out, &[DUMMY_FTC_KEY]);
    assert!(
        out.status.success(),
        "{} param query failed: {}",
        c.op_name,
        String::from_utf8_lossy(&out.stderr)
    );

    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["provenance"]["data_id"], c.data_id);

    let reqs = mock.recorded();
    assert_eq!(reqs.len(), 1);
    let req = &reqs[0];
    assert_eq!(req.path, c.expected_path);
    assert!(
        req.raw_query.contains(&format!("{}=", c.key_param)),
        "{} expected {} in raw_query '{}'",
        c.op_name,
        c.key_param,
        req.raw_query
    );
    let wrong_key = if c.key_param == "ServiceKey" {
        "serviceKey="
    } else {
        "ServiceKey="
    };
    assert!(
        !req.raw_query.contains(wrong_key),
        "{} sent wrong key casing '{}' in '{}'",
        c.op_name,
        wrong_key,
        req.raw_query
    );
    assert_eq!(query_param(req, "pageNo"), Some("1"));
    assert_eq!(query_param(req, "numOfRows"), Some("10"));
    for (k, v) in c.expected_query_pairs {
        assert_eq!(
            query_param(req, k),
            Some(*v),
            "{} wire query param '{}' mismatch in '{}'",
            c.op_name,
            k,
            req.raw_query
        );
    }
}

fn run_tier1_04_mcp_tool_call(c: &OpSpecCase) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes(c.flat_fixture);
    let expected_path = c.expected_path.to_string();
    let mock = MockServer::start(move |req| {
        if req.path == expected_path {
            MockResponse::xml(body.clone())
        } else {
            MockResponse::text_status(404, b"not found".to_vec())
        }
    });

    let mut session = McpSession::spawn(
        ws.path(),
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    let init = session.initialize_and_confirm();
    assert!(init.get("result").is_some());

    let mcp_args: Value = serde_json::from_str(c.mcp_args).expect("valid mcp args json");
    let resp = session.call_tool(c.mcp_tool, mcp_args);
    let payload = tool_result_json(&resp);
    let items = payload["items"].as_array().expect("mcp items array");
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .any(|it| it.get(c.assert_field).and_then(Value::as_str) == Some(c.flat_assert_val)),
        "{} mcp missing {}={}",
        c.op_name,
        c.assert_field,
        c.flat_assert_val
    );

    let (status, _stdout_lines, _stderr) = session.finish(&[DUMMY_FTC_KEY]);
    assert!(status.success());
}

fn run_tier1_05_csv_and_jsonl(c: &OpSpecCase) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes(c.flat_fixture);
    let expected_path = c.expected_path.to_string();
    let mock = MockServer::start(move |req| {
        if req.path == expected_path {
            MockResponse::xml(body.clone())
        } else {
            MockResponse::text_status(404, b"not found".to_vec())
        }
    });

    let mut csv_args = Vec::new();
    let mut jsonl_args = Vec::new();
    if c.op_name == "publicYmListApi" {
        csv_args.push("public-ym");
        jsonl_args.push("public-ym");
    } else {
        csv_args.push("query");
        csv_args.push(c.op_name);
        csv_args.extend_from_slice(c.cli_base_args);
        jsonl_args.push("query");
        jsonl_args.push(c.op_name);
        jsonl_args.extend_from_slice(c.cli_base_args);
    }
    csv_args.extend_from_slice(&["--format", "csv"]);
    jsonl_args.extend_from_slice(&["--format", "jsonl"]);

    let out_csv = run_cli(
        ws.path(),
        &csv_args,
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out_csv, &[DUMMY_FTC_KEY]);
    assert!(
        out_csv.status.success(),
        "{} csv failed: {}",
        c.op_name,
        String::from_utf8_lossy(&out_csv.stderr)
    );
    let mut rdr = csv::Reader::from_reader(out_csv.stdout.as_slice());
    let headers = rdr.headers().expect("csv headers").clone();
    let op_idx = headers
        .iter()
        .position(|h| h == "_operation")
        .expect("_operation header");
    let id_idx = headers
        .iter()
        .position(|h| h == "_data_id")
        .expect("_data_id header");
    let field_idx = headers
        .iter()
        .position(|h| h == c.assert_field)
        .expect("target field header");
    let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.expect("csv row")).collect();
    assert!(!rows.is_empty());
    assert!(
        rows.iter()
            .all(|r| &r[op_idx] == c.op_name && &r[id_idx] == c.data_id)
    );
    assert!(rows.iter().any(|r| &r[field_idx] == c.flat_assert_val));

    let out_jsonl = run_cli(
        ws.path(),
        &jsonl_args,
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert_zero_secret_leaks_output(&out_jsonl, &[DUMMY_FTC_KEY]);
    assert!(out_jsonl.status.success());
    let jsonl_text = String::from_utf8(out_jsonl.stdout).expect("utf8 jsonl");
    let lines: Vec<Value> = jsonl_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).expect("valid jsonl line"))
        .collect();
    assert!(lines.len() >= 2);
    assert_eq!(lines[0]["record_type"], "provenance");
    assert_eq!(lines[0]["provenance"]["data_id"], c.data_id);
    assert!(
        lines[1..]
            .iter()
            .any(|l| l["record_type"] == "item" && l["item"][c.assert_field] == c.flat_assert_val)
    );
}

const F01: OpSpecCase = OpSpecCase {
    op_name: "publicYmListApi",
    data_id: "15091910",
    expected_path: "/publicYmList/publicYmListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/01_publicYmList.xml",
    wrapper_fixture: "ftc/wrapper/01_publicYmList_response.xml",
    cli_base_args: &[],
    cli_param_args: &["--job-se-code", "0001", "--presentn-year", "2025"],
    expected_query_pairs: &[("jobSeCode", "0001"), ("presentnYear", "2025")],
    mcp_tool: "egroup_get_public_ym",
    mcp_args: r#"{"job_se_code":"0001"}"#,
    assert_field: "othbcYm",
    flat_assert_val: "202505",
    wrapper_assert_val: "202505",
    expected_unit_substr: None,
};

const F02: OpSpecCase = OpSpecCase {
    op_name: "appnGroupSttusListApi",
    data_id: "15091886",
    expected_path: "/appnGroupSttusList/appnGroupSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/02_appnGroupSttusList.xml",
    wrapper_fixture: "ftc/wrapper/02_appnGroupSttusList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &["--presentn-year", "202505"],
    expected_query_pairs: &[("presentnYear", "202505")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"appnGroupSttusListApi","presentn_year":"202505"}"#,
    assert_field: "smerNm",
    flat_assert_val: "홍길동테스트",
    wrapper_assert_val: "홍길동테스트",
    expected_unit_substr: None,
};

const F03: OpSpecCase = OpSpecCase {
    op_name: "appnGroupAssetsListApi",
    data_id: "15091890",
    expected_path: "/appnGroupAssetsList/appnGroupAssetsListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/03_appnGroupAssetsList.xml",
    wrapper_fixture: "ftc/wrapper/03_appnGroupAssetsList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &["--presentn-year", "202505", "--unity-grup-code", "K9000001"],
    expected_query_pairs: &[("presentnYear", "202505"), ("unityGrupCode", "K9000001")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"appnGroupAssetsListApi","presentn_year":"202505"}"#,
    assert_field: "assetsTotamt",
    flat_assert_val: "1,234,567",
    wrapper_assert_val: "1,234,567",
    expected_unit_substr: Some("10억원"),
};

const F04: OpSpecCase = OpSpecCase {
    op_name: "appnGroupAffiListApi",
    data_id: "15091891",
    expected_path: "/appnGroupAffiList/appnGroupAffiListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/04_appnGroupAffiList.xml",
    wrapper_fixture: "ftc/wrapper/04_appnGroupAffiList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &["--presentn-year", "202505", "--unity-grup-code", "K9000001"],
    expected_query_pairs: &[("presentnYear", "202505"), ("unityGrupCode", "K9000001")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"appnGroupAffiListApi","presentn_year":"202505"}"#,
    assert_field: "jurirno",
    flat_assert_val: "0012345678901",
    wrapper_assert_val: "0012345678901",
    expected_unit_substr: None,
};

const F05: OpSpecCase = OpSpecCase {
    op_name: "affiliationCompSttusListApi",
    data_id: "15091894",
    expected_path: "/affiliationCompSttusList/affiliationCompSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/05_affiliationCompSttusList.xml",
    wrapper_fixture: "ftc/wrapper/05_affiliationCompSttusList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &[
        "--presentn-year",
        "202505",
        "--unity-grup-code",
        "K9000001",
        "--jurirno",
        "0012345678901",
    ],
    expected_query_pairs: &[
        ("presentnYear", "202505"),
        ("unityGrupCode", "K9000001"),
        ("jurirno", "0012345678901"),
    ],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"affiliationCompSttusListApi","presentn_year":"202505"}"#,
    assert_field: "indutyCode",
    flat_assert_val: "J58221",
    wrapper_assert_val: "J58221",
    expected_unit_substr: None,
};

const F06: OpSpecCase = OpSpecCase {
    op_name: "financeCompSttusListApi",
    data_id: "15091895",
    expected_path: "/financeCompSttusList/financeCompSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/06_financeCompSttusList.xml",
    wrapper_fixture: "ftc/wrapper/06_financeCompSttusList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &[
        "--presentn-year",
        "202505",
        "--unity-grup-code",
        "K9000001",
        "--bizrno",
        "0012345678",
    ],
    expected_query_pairs: &[
        ("presentnYear", "202505"),
        ("unityGrupCode", "K9000001"),
        ("bizrno", "0012345678"),
    ],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"financeCompSttusListApi","presentn_year":"202505"}"#,
    assert_field: "thstrmNtpfAmount",
    flat_assert_val: "-12,345",
    wrapper_assert_val: "-12,345",
    expected_unit_substr: None,
};

const F07: OpSpecCase = OpSpecCase {
    op_name: "executiveCompSttusListApi",
    data_id: "15091898",
    expected_path: "/executiveCompSttusList/executiveCompSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/07_executiveCompSttusList.xml",
    wrapper_fixture: "ftc/wrapper/07_executiveCompSttusList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &["--presentn-year", "202505", "--jurirno", "0012345678901"],
    expected_query_pairs: &[("presentnYear", "202505"), ("jurirno", "0012345678901")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"executiveCompSttusListApi","presentn_year":"202505"}"#,
    assert_field: "exctvNm",
    flat_assert_val: "홍길동테스트",
    wrapper_assert_val: "홍길동테스트",
    expected_unit_substr: None,
};

const F08: OpSpecCase = OpSpecCase {
    op_name: "stockholderCompSttusListApi",
    data_id: "15091900",
    expected_path: "/stockholderCompSttusList/stockholderCompSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/08_stockholderCompSttusList.xml",
    wrapper_fixture: "ftc/wrapper/08_stockholderCompSttusList_response.xml",
    cli_base_args: &["--presentn-year", "202505"],
    cli_param_args: &["--presentn-year", "202505", "--bizrno", "0012345678"],
    expected_query_pairs: &[("presentnYear", "202505"), ("bizrno", "0012345678")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"stockholderCompSttusListApi","presentn_year":"202505"}"#,
    assert_field: "posesnStockCo",
    flat_assert_val: "1,000,000",
    wrapper_assert_val: "1,000,000",
    expected_unit_substr: None,
};

const F09: OpSpecCase = OpSpecCase {
    op_name: "typeOfBusinessCompSttusListApi",
    data_id: "15091902",
    expected_path: "/typeOfBusinessCompSttusList/typeOfBusinessCompSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/09_typeOfBusinessCompSttusList.xml",
    wrapper_fixture: "ftc/wrapper/09_typeOfBusinessCompSttusList_response.xml",
    cli_base_args: &["--presentn-year", "202305"],
    cli_param_args: &["--presentn-year", "202305", "--unity-grup-code", "K9000001"],
    expected_query_pairs: &[("presentnYear", "202305"), ("unityGrupCode", "K9000001")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"typeOfBusinessCompSttusListApi","presentn_year":"202305"}"#,
    assert_field: "reprsntGoodsCn",
    flat_assert_val: "합성 클라우드 플랫폼",
    wrapper_assert_val: "합성 클라우드 플랫폼",
    expected_unit_substr: None,
};

const F10: OpSpecCase = OpSpecCase {
    op_name: "tyAssetsRentDelngDtlsListApi",
    data_id: "15093659",
    expected_path: "/tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi",
    key_param: "serviceKey",
    flat_fixture: "ftc/flat/10_tyAssetsRentDelngDtlsList.xml",
    wrapper_fixture: "ftc/wrapper/10_tyAssetsRentDelngDtlsList_response.xml",
    cli_base_args: &[],
    cli_param_args: &[
        "--pd-begin-presentn-ym",
        "20250101",
        "--pd-end-presentn-ym",
        "20250228",
        "--unity-grup-code",
        "K9000001",
    ],
    expected_query_pairs: &[
        ("pdBeginPresentnYm", "20250101"),
        ("pdEndPresentnYm", "20250228"),
        ("unityGrupCode", "K9000001"),
    ],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"tyAssetsRentDelngDtlsListApi"}"#,
    assert_field: "incrprDe",
    flat_assert_val: "20250115",
    wrapper_assert_val: "20250115",
    expected_unit_substr: None,
};

const F11: OpSpecCase = OpSpecCase {
    op_name: "grupRotatInvstmntListApi",
    data_id: "15093661",
    expected_path: "/grupRotatInvstmntList/grupRotatInvstmntListApi",
    key_param: "serviceKey",
    flat_fixture: "ftc/flat/11_grupRotatInvstmntList.xml",
    wrapper_fixture: "ftc/wrapper/11_grupRotatInvstmntList_response.xml",
    cli_base_args: &["--presentn-ym", "202409"],
    cli_param_args: &["--presentn-ym", "202409"],
    expected_query_pairs: &[("presentnYm", "202409")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"grupRotatInvstmntListApi","presentn_ym":"202409"}"#,
    assert_field: "rotatInvstmntLoopCo",
    flat_assert_val: "2",
    wrapper_assert_val: "2",
    expected_unit_substr: None,
};

const F12: OpSpecCase = OpSpecCase {
    op_name: "sllInnerQotaListApi",
    data_id: "15093663",
    expected_path: "/sllInnerQotaList/sllInnerQotaListApi",
    key_param: "serviceKey",
    flat_fixture: "ftc/flat/12_sllInnerQotaList.xml",
    wrapper_fixture: "ftc/wrapper/12_sllInnerQotaList_response.xml",
    cli_base_args: &["--presentn-ym", "202409"],
    cli_param_args: &["--presentn-ym", "202409"],
    expected_query_pairs: &[("presentnYm", "202409")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"sllInnerQotaListApi","presentn_ym":"202409"}"#,
    assert_field: "prvYearCaplAmount",
    flat_assert_val: "1,449,820",
    wrapper_assert_val: "1,449,820",
    expected_unit_substr: Some("백만원"),
};

const F13: OpSpecCase = OpSpecCase {
    op_name: "innerQotaEqltrmCmprUnityListApi",
    data_id: "15093666",
    expected_path: "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi",
    key_param: "serviceKey",
    flat_fixture: "ftc/flat/13_innerQotaEqltrmCmprUnityList.xml",
    wrapper_fixture: "ftc/wrapper/13_innerQotaEqltrmCmprUnityList_response.xml",
    cli_base_args: &["--unity-grup-code", "K9000001"],
    cli_param_args: &["--unity-grup-code", "K9000001"],
    expected_query_pairs: &[("unityGrupCode", "K9000001")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"innerQotaEqltrmCmprUnityListApi","unity_grup_code":"K9000001"}"#,
    assert_field: "caplAmount",
    flat_assert_val: "1,520,100",
    wrapper_assert_val: "1,449,820",
    expected_unit_substr: Some("백만원"),
};

const F14: OpSpecCase = OpSpecCase {
    op_name: "innerQotaEqltrmCmprAssetsListApi",
    data_id: "15093666",
    expected_path: "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi",
    key_param: "serviceKey",
    flat_fixture: "ftc/flat/14_innerQotaEqltrmCmprAssetsList.xml",
    wrapper_fixture: "ftc/wrapper/14_innerQotaEqltrmCmprAssetsList_response.xml",
    cli_base_args: &["--presentn-ym", "202409"],
    cli_param_args: &["--presentn-ym", "202409"],
    expected_query_pairs: &[("presentnYm", "202409")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"innerQotaEqltrmCmprAssetsListApi","presentn_ym":"202409"}"#,
    assert_field: "curYearCaplAmount",
    flat_assert_val: "1,520,100",
    wrapper_assert_val: "1,520,100",
    expected_unit_substr: Some("백만원"),
};

const F15: OpSpecCase = OpSpecCase {
    op_name: "holdingGenFinCompSttusListApi",
    data_id: "15091905",
    expected_path: "/holdingGenFinCompSttusList/holdingGenFinCompSttusListApi",
    key_param: "ServiceKey",
    flat_fixture: "ftc/flat/15_holdingGenFinCompSttusList.xml",
    wrapper_fixture: "ftc/wrapper/15_holdingGenFinCompSttusList_response.xml",
    cli_base_args: &["--presentn-ym", "202412"],
    cli_param_args: &["--presentn-ym", "202412"],
    expected_query_pairs: &[("presentnYm", "202412")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"holdingGenFinCompSttusListApi","presentn_ym":"202412"}"#,
    assert_field: "debtRate",
    flat_assert_val: "42.15",
    wrapper_assert_val: "42.15",
    expected_unit_substr: None,
};

const F16: OpSpecCase = OpSpecCase {
    op_name: "holdingProgCompStusListApi",
    data_id: "15091909",
    expected_path: "/holdingProgCompSttusList/holdingProgCompStusListApi",
    key_param: "serviceKey",
    flat_fixture: "ftc/flat/16_holdingProgCompStusList.xml",
    wrapper_fixture: "ftc/wrapper/16_holdingProgCompStusList_response.xml",
    cli_base_args: &["--presentn-ym", "202412"],
    cli_param_args: &["--presentn-ym", "202412", "--jurirno", "9900000000010"],
    expected_query_pairs: &[("presentnYm", "202412"), ("jurirno", "9900000000010")],
    mcp_tool: "egroup_query",
    mcp_args: r#"{"operation":"holdingProgCompStusListApi","presentn_ym":"202412"}"#,
    assert_field: "cdpnyQotaRate",
    flat_assert_val: "51.25",
    wrapper_assert_val: "51.25",
    expected_unit_substr: None,
};

// Explicit 80 individual #[test] functions for crystal-clear `cargo test -- --list`
macro_rules! def_op_suite {
    ($t01:ident, $t02:ident, $t03:ident, $t04:ident, $t05:ident, $spec:ident) => {
        #[test]
        fn $t01() {
            run_tier1_01_flat_cli_json(&$spec);
        }
        #[test]
        fn $t02() {
            run_tier1_02_wrapper_cli_json(&$spec);
        }
        #[test]
        fn $t03() {
            run_tier1_03_wire_params_and_key_casing(&$spec);
        }
        #[test]
        fn $t04() {
            run_tier1_04_mcp_tool_call(&$spec);
        }
        #[test]
        fn $t05() {
            run_tier1_05_csv_and_jsonl(&$spec);
        }
    };
}

def_op_suite!(
    t1_f01_01_public_ym_flat_json,
    t1_f01_02_public_ym_wrapper_json,
    t1_f01_03_public_ym_wire_params,
    t1_f01_04_public_ym_mcp_tool,
    t1_f01_05_public_ym_csv_jsonl,
    F01
);
def_op_suite!(
    t1_f02_01_appn_group_sttus_flat_json,
    t1_f02_02_appn_group_sttus_wrapper_json,
    t1_f02_03_appn_group_sttus_wire_params,
    t1_f02_04_appn_group_sttus_mcp_tool,
    t1_f02_05_appn_group_sttus_csv_jsonl,
    F02
);
def_op_suite!(
    t1_f03_01_appn_group_assets_flat_json,
    t1_f03_02_appn_group_assets_wrapper_json,
    t1_f03_03_appn_group_assets_wire_params,
    t1_f03_04_appn_group_assets_mcp_tool,
    t1_f03_05_appn_group_assets_csv_jsonl,
    F03
);
def_op_suite!(
    t1_f04_01_appn_group_affi_flat_json,
    t1_f04_02_appn_group_affi_wrapper_json,
    t1_f04_03_appn_group_affi_wire_params,
    t1_f04_04_appn_group_affi_mcp_tool,
    t1_f04_05_appn_group_affi_csv_jsonl,
    F04
);
def_op_suite!(
    t1_f05_01_affiliation_comp_flat_json,
    t1_f05_02_affiliation_comp_wrapper_json,
    t1_f05_03_affiliation_comp_wire_params,
    t1_f05_04_affiliation_comp_mcp_tool,
    t1_f05_05_affiliation_comp_csv_jsonl,
    F05
);
def_op_suite!(
    t1_f06_01_finance_comp_flat_json,
    t1_f06_02_finance_comp_wrapper_json,
    t1_f06_03_finance_comp_wire_params,
    t1_f06_04_finance_comp_mcp_tool,
    t1_f06_05_finance_comp_csv_jsonl,
    F06
);
def_op_suite!(
    t1_f07_01_executive_comp_flat_json,
    t1_f07_02_executive_comp_wrapper_json,
    t1_f07_03_executive_comp_wire_params,
    t1_f07_04_executive_comp_mcp_tool,
    t1_f07_05_executive_comp_csv_jsonl,
    F07
);
def_op_suite!(
    t1_f08_01_stockholder_comp_flat_json,
    t1_f08_02_stockholder_comp_wrapper_json,
    t1_f08_03_stockholder_comp_wire_params,
    t1_f08_04_stockholder_comp_mcp_tool,
    t1_f08_05_stockholder_comp_csv_jsonl,
    F08
);
def_op_suite!(
    t1_f09_01_type_of_business_flat_json,
    t1_f09_02_type_of_business_wrapper_json,
    t1_f09_03_type_of_business_wire_params,
    t1_f09_04_type_of_business_mcp_tool,
    t1_f09_05_type_of_business_csv_jsonl,
    F09
);
def_op_suite!(
    t1_f10_01_ty_assets_rent_flat_json,
    t1_f10_02_ty_assets_rent_wrapper_json,
    t1_f10_03_ty_assets_rent_wire_params,
    t1_f10_04_ty_assets_rent_mcp_tool,
    t1_f10_05_ty_assets_rent_csv_jsonl,
    F10
);
def_op_suite!(
    t1_f11_01_grup_rotat_flat_json,
    t1_f11_02_grup_rotat_wrapper_json,
    t1_f11_03_grup_rotat_wire_params,
    t1_f11_04_grup_rotat_mcp_tool,
    t1_f11_05_grup_rotat_csv_jsonl,
    F11
);
def_op_suite!(
    t1_f12_01_sll_inner_qota_flat_json,
    t1_f12_02_sll_inner_qota_wrapper_json,
    t1_f12_03_sll_inner_qota_wire_params,
    t1_f12_04_sll_inner_qota_mcp_tool,
    t1_f12_05_sll_inner_qota_csv_jsonl,
    F12
);
def_op_suite!(
    t1_f13_01_inner_qota_unity_flat_json,
    t1_f13_02_inner_qota_unity_wrapper_json,
    t1_f13_03_inner_qota_unity_wire_params,
    t1_f13_04_inner_qota_unity_mcp_tool,
    t1_f13_05_inner_qota_unity_csv_jsonl,
    F13
);
def_op_suite!(
    t1_f14_01_inner_qota_assets_flat_json,
    t1_f14_02_inner_qota_assets_wrapper_json,
    t1_f14_03_inner_qota_assets_wire_params,
    t1_f14_04_inner_qota_assets_mcp_tool,
    t1_f14_05_inner_qota_assets_csv_jsonl,
    F14
);
def_op_suite!(
    t1_f15_01_holding_gen_fin_flat_json,
    t1_f15_02_holding_gen_fin_wrapper_json,
    t1_f15_03_holding_gen_fin_wire_params,
    t1_f15_04_holding_gen_fin_mcp_tool,
    t1_f15_05_holding_gen_fin_csv_jsonl,
    F15
);
def_op_suite!(
    t1_f16_01_holding_prog_flat_json,
    t1_f16_02_holding_prog_wrapper_json,
    t1_f16_03_holding_prog_wire_params,
    t1_f16_04_holding_prog_mcp_tool,
    t1_f16_05_holding_prog_csv_jsonl,
    F16
);
