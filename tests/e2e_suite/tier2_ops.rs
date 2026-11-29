#![cfg(feature = "test-loopback")]

use crate::harness::loopback::{MockResponse, MockServer};
use crate::harness::{
    DUMMY_FTC_KEY, assert_zero_secret_leaks_output, isolated_workspace, read_fixture_bytes, run_cli,
};
use serde_json::Value;

struct OpTier2Case {
    op_name: &'static str,
    valid_args: &'static [&'static str],
    invalid_args: &'static [&'static str],
    use_public_ym_subcmd: bool,
}

fn run_t2_01_invalid_param(c: &OpTier2Case) {
    let ws = isolated_workspace();
    let mock =
        MockServer::start(|_| MockResponse::text_status(500, b"should not be called".to_vec()));
    let mut args = vec!["query", c.op_name];
    args.extend_from_slice(c.invalid_args);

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
        !out.status.success(),
        "{} invalid param should fail",
        c.op_name
    );
    assert!(
        out.stdout.is_empty(),
        "{} stdout must be empty on error",
        c.op_name
    );
    assert!(
        !out.stderr.is_empty(),
        "{} stderr must explain error",
        c.op_name
    );
    assert!(
        mock.recorded().is_empty(),
        "{} invalid input must fail pre-flight with 0 requests",
        c.op_name
    );
}

fn run_t2_02_empty_total_count_0(c: &OpTier2Case) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/empty_normal_totalCount_0.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let mut args = Vec::new();
    if c.use_public_ym_subcmd {
        args.push("public-ym");
    } else {
        args.push("query");
        args.push(c.op_name);
        args.extend_from_slice(c.valid_args);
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
        "{} totalCount=0 must exit 0: {}",
        c.op_name,
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(parsed["items"].as_array().unwrap().len(), 0);
}

fn run_t2_03_http_403_reason_30(c: &OpTier2Case) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml");
    let mock = MockServer::start(move |_| MockResponse::xml_status(403, body.clone()));

    let mut args = Vec::new();
    if c.use_public_ym_subcmd {
        args.push("public-ym");
    } else {
        args.push("query");
        args.push(c.op_name);
        args.extend_from_slice(c.valid_args);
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
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("403") || stderr.contains("30"),
        "{} stderr missing 403/30: {stderr}",
        c.op_name
    );
}

fn run_t2_04_service_error_10(c: &OpTier2Case) {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/errors/service_error_10_invalid_param.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let mut args = Vec::new();
    if c.use_public_ym_subcmd {
        args.push("public-ym");
    } else {
        args.push("query");
        args.push(c.op_name);
        args.extend_from_slice(c.valid_args);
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
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("10") || stderr.contains("INVALID_REQUEST_PARAMETER_ERROR"),
        "{} stderr missing resultCode=10: {stderr}",
        c.op_name
    );
}

const C01: OpTier2Case = OpTier2Case {
    op_name: "publicYmListApi",
    valid_args: &[],
    invalid_args: &["--job-se-code", "9999"],
    use_public_ym_subcmd: true,
};
const C02: OpTier2Case = OpTier2Case {
    op_name: "appnGroupSttusListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C03: OpTier2Case = OpTier2Case {
    op_name: "appnGroupAssetsListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C04: OpTier2Case = OpTier2Case {
    op_name: "appnGroupAffiListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C05: OpTier2Case = OpTier2Case {
    op_name: "affiliationCompSttusListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C06: OpTier2Case = OpTier2Case {
    op_name: "financeCompSttusListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C07: OpTier2Case = OpTier2Case {
    op_name: "executiveCompSttusListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C08: OpTier2Case = OpTier2Case {
    op_name: "stockholderCompSttusListApi",
    valid_args: &["--presentn-year", "202505"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C09: OpTier2Case = OpTier2Case {
    op_name: "typeOfBusinessCompSttusListApi",
    valid_args: &["--presentn-year", "202305"],
    invalid_args: &["--presentn-year", "202513"],
    use_public_ym_subcmd: false,
};
const C10: OpTier2Case = OpTier2Case {
    op_name: "tyAssetsRentDelngDtlsListApi",
    valid_args: &[],
    invalid_args: &["--pd-begin-presentn-ym", "20251301"],
    use_public_ym_subcmd: false,
};
const C11: OpTier2Case = OpTier2Case {
    op_name: "grupRotatInvstmntListApi",
    valid_args: &["--presentn-ym", "202409"],
    invalid_args: &["--presentn-ym", "202413"],
    use_public_ym_subcmd: false,
};
const C12: OpTier2Case = OpTier2Case {
    op_name: "sllInnerQotaListApi",
    valid_args: &["--presentn-ym", "202409"],
    invalid_args: &["--presentn-ym", "202413"],
    use_public_ym_subcmd: false,
};
const C13: OpTier2Case = OpTier2Case {
    op_name: "innerQotaEqltrmCmprUnityListApi",
    valid_args: &["--unity-grup-code", "K9000001"],
    invalid_args: &["--unity-grup-code", "BAD"],
    use_public_ym_subcmd: false,
};
const C14: OpTier2Case = OpTier2Case {
    op_name: "innerQotaEqltrmCmprAssetsListApi",
    valid_args: &["--presentn-ym", "202409"],
    invalid_args: &["--presentn-ym", "202413"],
    use_public_ym_subcmd: false,
};
const C15: OpTier2Case = OpTier2Case {
    op_name: "holdingGenFinCompSttusListApi",
    valid_args: &["--presentn-ym", "202412"],
    invalid_args: &["--presentn-ym", "202413"],
    use_public_ym_subcmd: false,
};
const C16: OpTier2Case = OpTier2Case {
    op_name: "holdingProgCompStusListApi",
    valid_args: &["--presentn-ym", "202412"],
    invalid_args: &["--presentn-ym", "202413"],
    use_public_ym_subcmd: false,
};

macro_rules! def_t2_common {
    ($t01:ident, $t02:ident, $t03:ident, $t04:ident, $case:ident) => {
        #[test]
        fn $t01() {
            run_t2_01_invalid_param(&$case);
        }
        #[test]
        fn $t02() {
            run_t2_02_empty_total_count_0(&$case);
        }
        #[test]
        fn $t03() {
            run_t2_03_http_403_reason_30(&$case);
        }
        #[test]
        fn $t04() {
            run_t2_04_service_error_10(&$case);
        }
    };
}

def_t2_common!(
    t2_f01_01_public_ym_invalid_job_se,
    t2_f01_02_public_ym_empty_0,
    t2_f01_03_public_ym_http_403,
    t2_f01_04_public_ym_service_10,
    C01
);
def_t2_common!(
    t2_f02_01_appn_sttus_invalid_ym,
    t2_f02_02_appn_sttus_empty_0,
    t2_f02_03_appn_sttus_http_403,
    t2_f02_04_appn_sttus_service_10,
    C02
);
def_t2_common!(
    t2_f03_01_appn_assets_invalid_ym,
    t2_f03_02_appn_assets_empty_0,
    t2_f03_03_appn_assets_http_403,
    t2_f03_04_appn_assets_service_10,
    C03
);
def_t2_common!(
    t2_f04_01_appn_affi_invalid_ym,
    t2_f04_02_appn_affi_empty_0,
    t2_f04_03_appn_affi_http_403,
    t2_f04_04_appn_affi_service_10,
    C04
);
def_t2_common!(
    t2_f05_01_affi_comp_invalid_ym,
    t2_f05_02_affi_comp_empty_0,
    t2_f05_03_affi_comp_http_403,
    t2_f05_04_affi_comp_service_10,
    C05
);
def_t2_common!(
    t2_f06_01_finance_comp_invalid_ym,
    t2_f06_02_finance_comp_empty_0,
    t2_f06_03_finance_comp_http_403,
    t2_f06_04_finance_comp_service_10,
    C06
);
def_t2_common!(
    t2_f07_01_exec_comp_invalid_ym,
    t2_f07_02_exec_comp_empty_0,
    t2_f07_03_exec_comp_http_403,
    t2_f07_04_exec_comp_service_10,
    C07
);
def_t2_common!(
    t2_f08_01_stock_comp_invalid_ym,
    t2_f08_02_stock_comp_empty_0,
    t2_f08_03_stock_comp_http_403,
    t2_f08_04_stock_comp_service_10,
    C08
);
def_t2_common!(
    t2_f09_01_biz_comp_invalid_ym,
    t2_f09_02_biz_comp_empty_0,
    t2_f09_03_biz_comp_http_403,
    t2_f09_04_biz_comp_service_10,
    C09
);
def_t2_common!(
    t2_f10_01_ty_assets_invalid_date,
    t2_f10_02_ty_assets_empty_0,
    t2_f10_03_ty_assets_http_403,
    t2_f10_04_ty_assets_service_10,
    C10
);
def_t2_common!(
    t2_f11_01_grup_rotat_invalid_ym,
    t2_f11_02_grup_rotat_empty_0,
    t2_f11_03_grup_rotat_http_403,
    t2_f11_04_grup_rotat_service_10,
    C11
);
def_t2_common!(
    t2_f12_01_sll_inner_invalid_ym,
    t2_f12_02_sll_inner_empty_0,
    t2_f12_03_sll_inner_http_403,
    t2_f12_04_sll_inner_service_10,
    C12
);
def_t2_common!(
    t2_f13_01_inner_unity_invalid_code,
    t2_f13_02_inner_unity_empty_0,
    t2_f13_03_inner_unity_http_403,
    t2_f13_04_inner_unity_service_10,
    C13
);
def_t2_common!(
    t2_f14_01_inner_assets_invalid_ym,
    t2_f14_02_inner_assets_empty_0,
    t2_f14_03_inner_assets_http_403,
    t2_f14_04_inner_assets_service_10,
    C14
);
def_t2_common!(
    t2_f15_01_holding_fin_invalid_ym,
    t2_f15_02_holding_fin_empty_0,
    t2_f15_03_holding_fin_http_403,
    t2_f15_04_holding_fin_service_10,
    C15
);
def_t2_common!(
    t2_f16_01_holding_prog_invalid_ym,
    t2_f16_02_holding_prog_empty_0,
    t2_f16_03_holding_prog_http_403,
    t2_f16_04_holding_prog_service_10,
    C16
);

// ============================================================================
// Operation-specific Tier 2 boundary cases (-05 for F01..F16)
// ============================================================================

#[test]
fn t2_f01_05_public_ym_invalid_year_and_num_of_rows_1001() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let out = run_cli(
        ws.path(),
        &[
            "query",
            "publicYmListApi",
            "--presentn-year",
            "202599",
            "--num-of-rows",
            "1001",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f02_05_appn_sttus_missing_required_and_page_bounds() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));

    let out_missing = run_cli(
        ws.path(),
        &["query", "appnGroupSttusListApi"],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out_missing.status.success());

    let out_bounds = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--page-no",
            "0",
            "--num-of-rows",
            "1001",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out_bounds.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f03_05_appn_assets_conditional_omitted_fields() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/conditional_omitted_fields_assets.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupAssetsListApi",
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
    let item = &parsed["items"][0];
    assert_eq!(item["rn"], "1");
    assert_eq!(item["assetsTotamt"], "1,234,567");
    assert!(item.get("unityGrupNm").is_none());
    assert!(item.get("unityGrupCode").is_none());
}

#[test]
fn t2_f04_05_appn_affi_invalid_unity_code_and_num_of_rows() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupAffiListApi",
            "--presentn-year",
            "202505",
            "--unity-grup-code",
            "BAD",
            "--num-of-rows",
            "1001",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f05_05_affi_comp_conditional_omitted_identity_tags() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/edge/conditional_omitted_fields_affiliation.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "affiliationCompSttusListApi",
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
    let item = &parsed["items"][0];
    assert_eq!(item["bizrno"], "0012345678");
    assert!(item.get("unityGrupNm").is_none());
    assert!(item.get("entrprsNm").is_none());
    assert!(item.get("jurirno").is_none());
}

#[test]
fn t2_f06_05_finance_comma_negative_na_preserved() {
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
    assert_eq!(parsed["items"][0]["assetsTotamt"], "1,234,567");
    assert_eq!(parsed["items"][0]["thstrmNtpfAmount"], "-9,876.50");
    assert_eq!(parsed["items"][1]["assetsTotamt"], "N/A");
    assert_eq!(parsed["items"][1]["thstrmNtpfAmount"], "-");
}

#[test]
fn t2_f07_05_exec_comp_invalid_12_digit_jurirno() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let out = run_cli(
        ws.path(),
        &[
            "query",
            "executiveCompSttusListApi",
            "--presentn-year",
            "202505",
            "--jurirno",
            "123456789012",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f08_05_stockholder_invalid_9_digit_bizrno() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let out = run_cli(
        ws.path(),
        &[
            "query",
            "stockholderCompSttusListApi",
            "--presentn-year",
            "202505",
            "--bizrno",
            "123456789",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f09_05_type_of_business_post_202305_cutoff_warning() {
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
    let warnings = parsed["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("202305")),
        "expected 202305 cutoff warning in {:?}",
        warnings
    );
}

#[test]
fn t2_f10_05_ty_assets_reversed_date_range() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let out = run_cli(
        ws.path(),
        &[
            "query",
            "tyAssetsRentDelngDtlsListApi",
            "--pd-begin-presentn-ym",
            "20250301",
            "--pd-end-presentn-ym",
            "20250101",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f11_05_grup_rotat_missing_presentn_ym_and_num_of_rows() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));

    let out1 = run_cli(
        ws.path(),
        &["query", "grupRotatInvstmntListApi"],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out1.status.success());

    let out2 = run_cli(
        ws.path(),
        &[
            "query",
            "grupRotatInvstmntListApi",
            "--presentn-ym",
            "202409",
            "--num-of-rows",
            "1001",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out2.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f12_05_sll_inner_qota_short_presentn_ym_and_unit_meta() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/12_sllInnerQotaList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out_bad = run_cli(
        ws.path(),
        &["query", "sllInnerQotaListApi", "--presentn-ym", "2024"],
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
    assert!(out_ok.status.success());
    let parsed: Value = serde_json::from_slice(&out_ok.stdout).expect("valid JSON");
    assert!(
        parsed["provenance"]["unit_note"]
            .as_str()
            .unwrap_or("")
            .contains("백만원")
    );
}

#[test]
fn t2_f13_05_inner_unity_url_exception_2a_requires_unity_code() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/13_innerQotaEqltrmCmprUnityList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out_bad = run_cli(
        ws.path(),
        &[
            "query",
            "innerQotaEqltrmCmprUnityListApi",
            "--presentn-ym",
            "202409",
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
            "innerQotaEqltrmCmprUnityListApi",
            "--unity-grup-code",
            "K9000001",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(out_ok.status.success());
    assert_eq!(
        mock.recorded()[0].path,
        "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi"
    );
}

#[test]
fn t2_f14_05_inner_assets_url_exception_2b_requires_presentn_ym() {
    let ws = isolated_workspace();
    let body = read_fixture_bytes("ftc/flat/14_innerQotaEqltrmCmprAssetsList.xml");
    let mock = MockServer::start(move |_| MockResponse::xml(body.clone()));

    let out_bad = run_cli(
        ws.path(),
        &[
            "query",
            "innerQotaEqltrmCmprAssetsListApi",
            "--unity-grup-code",
            "K9000001",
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
    assert!(out_ok.status.success());
    assert_eq!(
        mock.recorded()[0].path,
        "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi"
    );
}

#[test]
fn t2_f15_05_holding_fin_month_00_and_page_0() {
    let ws = isolated_workspace();
    let mock = MockServer::start(|_| MockResponse::text_status(500, b"unexpected".to_vec()));
    let out = run_cli(
        ws.path(),
        &[
            "query",
            "holdingGenFinCompSttusListApi",
            "--presentn-ym",
            "202400",
            "--page-no",
            "0",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(!out.status.success());
    assert!(mock.recorded().is_empty());
}

#[test]
fn t2_f16_05_holding_prog_url_exception_1_omitted_field_and_400_12() {
    let ws = isolated_workspace();
    let ok_body = read_fixture_bytes("ftc/edge/conditional_omitted_fields_holding_prog.xml");
    let err_400 = read_fixture_bytes("ftc/errors/http_400_url_exception_wrong_sttus_12.xml");
    let mock_ok = MockServer::start(move |_| MockResponse::xml(ok_body.clone()));

    // Typo double-t operation_path rejected pre-flight
    let out_typo = run_cli(
        ws.path(),
        &[
            "query",
            "holdingProgCompSttusListApi",
            "--presentn-ym",
            "202412",
        ],
        &[
            ("EGROUP_API_KEY", DUMMY_FTC_KEY),
            ("EGROUP_TEST_FTC_BASE_URL", &mock_ok.base_url),
        ],
    );
    assert!(!out_typo.status.success());
    assert!(mock_ok.recorded().is_empty());

    // Valid single-t operation_path + omitted fnncSeNm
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
    let parsed: Value = serde_json::from_slice(&out_ok.stdout).expect("valid JSON");
    assert!(parsed["items"][0].get("fnncSeNm").is_none());

    // Gateway HTTP 400 reasonCode=12 classification
    let mock_400 = MockServer::start(move |_| MockResponse::xml_status(400, err_400.clone()));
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
    assert!(
        stderr.contains("12") || stderr.contains("NO_OPENAPI_SERVICE_ERROR"),
        "expected reasonCode 12 in stderr: {stderr}"
    );
}
