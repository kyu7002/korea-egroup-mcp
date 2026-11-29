use korea_egroup_mcp::{
    ClientConfig, EgroupError, EgroupHttpClient, FTC_ALLOWED_HOSTS, FTC_API_BASE_URL,
    OPENDART_ALLOWED_HOSTS, OPENDART_API_BASE_URL, OpenDartClient, OperationId, QueryParams,
    SecretString, TlsBackendKind, all_operations, build_endpoint_url, build_query_params,
    find_operation_by_path, load_ftc_api_key_with, load_opendart_api_key_with, redact_secrets,
    validate_endpoint_url, validate_safe_path,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

#[test]
fn registry_has_16_unique_operations_and_15_data_ids() {
    let ops = all_operations();
    assert_eq!(ops.len(), 16, "expected exactly 16 FTC operations");

    let unique_ids: BTreeSet<OperationId> = ops.iter().map(|op| op.id).collect();
    assert_eq!(unique_ids.len(), 16);

    let unique_op_paths: BTreeSet<&str> = ops.iter().map(|op| op.operation_path).collect();
    assert_eq!(unique_op_paths.len(), 16);

    let unique_data_ids: BTreeSet<&str> = ops.iter().map(|op| op.data_id).collect();
    assert_eq!(
        unique_data_ids.len(),
        15,
        "expected 15 distinct data.go.kr services"
    );

    for op in ops {
        let found =
            find_operation_by_path(op.operation_path).expect("operation path should resolve");
        assert_eq!(found.id, op.id);
        let parsed: OperationId = op.operation_path.parse().expect("FromStr should succeed");
        assert_eq!(parsed, op.id);
        assert_eq!(op.id.to_string(), op.operation_path);
    }
}

#[test]
fn registry_url_exception_1_holding_prog_single_t() {
    let spec = OperationId::HoldingProgCompStusList.spec();
    assert_eq!(spec.data_id, "15091909");
    assert_eq!(spec.service_path, "holdingProgCompSttusList");
    assert_eq!(spec.operation_path, "holdingProgCompStusListApi");

    let base = Url::parse(FTC_API_BASE_URL).unwrap();
    let url = build_endpoint_url(&base, spec).unwrap();
    assert_eq!(
        url.as_str(),
        "https://apis.data.go.kr/1130000/holdingProgCompSttusList/holdingProgCompStusListApi"
    );

    assert!(
        find_operation_by_path("holdingProgCompSttusListApi").is_none(),
        "double-t variant must be rejected"
    );
    assert!(
        "holdingProgCompSttusListApi"
            .parse::<OperationId>()
            .is_err(),
        "FromStr must reject double-t variant"
    );
    assert!(
        serde_json::from_str::<OperationId>("\"holdingProgCompSttusListApi\"").is_err(),
        "serde deserialization must reject double-t variant"
    );
}

#[test]
fn registry_url_exception_2_inner_qota_dual_ops() {
    let unity = OperationId::InnerQotaEqltrmCmprUnityList.spec();
    let assets = OperationId::InnerQotaEqltrmCmprAssetsList.spec();

    assert_eq!(unity.data_id, "15093666");
    assert_eq!(assets.data_id, "15093666");
    assert_eq!(unity.service_path, "innerQotaEqltrmCmprList");
    assert_eq!(assets.service_path, "innerQotaEqltrmCmprList");
    assert_eq!(unity.operation_path, "innerQotaEqltrmCmprUnityListApi");
    assert_eq!(assets.operation_path, "innerQotaEqltrmCmprAssetsListApi");

    assert_eq!(unity.required_params.len(), 1);
    assert_eq!(unity.required_params[0].name, "unityGrupCode");
    assert_eq!(assets.required_params.len(), 1);
    assert_eq!(assets.required_params[0].name, "presentnYm");

    let base = Url::parse(FTC_API_BASE_URL).unwrap();
    assert_eq!(
        build_endpoint_url(&base, unity).unwrap().as_str(),
        "https://apis.data.go.kr/1130000/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi"
    );
    assert_eq!(
        build_endpoint_url(&base, assets).unwrap().as_str(),
        "https://apis.data.go.kr/1130000/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi"
    );
}

#[test]
fn registry_all_16_routes_build_exact_urls() {
    let expected: [(&str, &str); 16] = [
        (
            "publicYmListApi",
            "https://apis.data.go.kr/1130000/publicYmList/publicYmListApi",
        ),
        (
            "appnGroupSttusListApi",
            "https://apis.data.go.kr/1130000/appnGroupSttusList/appnGroupSttusListApi",
        ),
        (
            "appnGroupAssetsListApi",
            "https://apis.data.go.kr/1130000/appnGroupAssetsList/appnGroupAssetsListApi",
        ),
        (
            "appnGroupAffiListApi",
            "https://apis.data.go.kr/1130000/appnGroupAffiList/appnGroupAffiListApi",
        ),
        (
            "affiliationCompSttusListApi",
            "https://apis.data.go.kr/1130000/affiliationCompSttusList/affiliationCompSttusListApi",
        ),
        (
            "financeCompSttusListApi",
            "https://apis.data.go.kr/1130000/financeCompSttusList/financeCompSttusListApi",
        ),
        (
            "executiveCompSttusListApi",
            "https://apis.data.go.kr/1130000/executiveCompSttusList/executiveCompSttusListApi",
        ),
        (
            "stockholderCompSttusListApi",
            "https://apis.data.go.kr/1130000/stockholderCompSttusList/stockholderCompSttusListApi",
        ),
        (
            "typeOfBusinessCompSttusListApi",
            "https://apis.data.go.kr/1130000/typeOfBusinessCompSttusList/typeOfBusinessCompSttusListApi",
        ),
        (
            "tyAssetsRentDelngDtlsListApi",
            "https://apis.data.go.kr/1130000/tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi",
        ),
        (
            "grupRotatInvstmntListApi",
            "https://apis.data.go.kr/1130000/grupRotatInvstmntList/grupRotatInvstmntListApi",
        ),
        (
            "sllInnerQotaListApi",
            "https://apis.data.go.kr/1130000/sllInnerQotaList/sllInnerQotaListApi",
        ),
        (
            "innerQotaEqltrmCmprUnityListApi",
            "https://apis.data.go.kr/1130000/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi",
        ),
        (
            "innerQotaEqltrmCmprAssetsListApi",
            "https://apis.data.go.kr/1130000/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi",
        ),
        (
            "holdingGenFinCompSttusListApi",
            "https://apis.data.go.kr/1130000/holdingGenFinCompSttusList/holdingGenFinCompSttusListApi",
        ),
        (
            "holdingProgCompStusListApi",
            "https://apis.data.go.kr/1130000/holdingProgCompSttusList/holdingProgCompStusListApi",
        ),
    ];

    let base = Url::parse(FTC_API_BASE_URL).unwrap();
    for (op_path, expected_url) in expected {
        let spec = find_operation_by_path(op_path).unwrap();
        let actual = build_endpoint_url(&base, spec).unwrap();
        assert_eq!(actual.as_str(), expected_url);
    }
}

#[test]
fn registry_metadata_cutoff_legacy_and_units() {
    let business = OperationId::TypeOfBusinessCompSttusList.spec();
    assert_eq!(business.availability_cutoff, Some("202305"));

    let changes = OperationId::TyAssetsRentDelngDtlsList.spec();
    assert!(changes.legacy_name_note.is_some());

    assert!(OperationId::AppnGroupAssetsList.spec().unit_note.is_some());
    assert!(OperationId::SllInnerQotaList.spec().unit_note.is_some());
    assert!(
        OperationId::InnerQotaEqltrmCmprUnityList
            .spec()
            .unit_note
            .is_some()
    );
    assert!(
        OperationId::InnerQotaEqltrmCmprAssetsList
            .spec()
            .unit_note
            .is_some()
    );
}

#[test]
fn validate_yyyymm_valid_and_invalid_months() {
    let spec = OperationId::AppnGroupSttusList.spec();

    let ok_q = QueryParams {
        presentn_year: Some("202105".to_string()),
        ..Default::default()
    };
    let built = build_query_params(spec, &ok_q).unwrap();
    assert!(built.contains(&("presentnYear", "202105".to_string())));

    for bad in ["202100", "202113", "2021", "20210501", "2021ab", ""] {
        let bad_q = QueryParams {
            presentn_year: Some(bad.to_string()),
            ..Default::default()
        };
        let err = build_query_params(spec, &bad_q).unwrap_err();
        assert!(
            matches!(err, EgroupError::InvalidInput { .. }),
            "expected error for {bad}"
        );
    }
}

#[test]
fn validate_yyyy_public_ym_vs_yyyymm() {
    let public_ym = OperationId::PublicYmList.spec();
    let ok_yyyy = QueryParams {
        presentn_year: Some("2024".to_string()),
        ..Default::default()
    };
    assert!(build_query_params(public_ym, &ok_yyyy).is_ok());

    let bad_yyyymm = QueryParams {
        presentn_year: Some("202405".to_string()),
        ..Default::default()
    };
    assert!(matches!(
        build_query_params(public_ym, &bad_yyyymm),
        Err(EgroupError::InvalidInput { .. })
    ));

    let sttus = OperationId::AppnGroupSttusList.spec();
    let ok_yyyymm = QueryParams {
        presentn_year: Some("202405".to_string()),
        ..Default::default()
    };
    assert!(build_query_params(sttus, &ok_yyyymm).is_ok());

    let bad_yyyy = QueryParams {
        presentn_year: Some("2024".to_string()),
        ..Default::default()
    };
    assert!(matches!(
        build_query_params(sttus, &bad_yyyy),
        Err(EgroupError::InvalidInput { .. })
    ));
}

#[test]
fn validate_yyyymmdd_leap_year_and_date_range() {
    let spec = OperationId::TyAssetsRentDelngDtlsList.spec();

    let ok_leap = QueryParams {
        pd_begin_presentn_ym: Some("20240229".to_string()),
        pd_end_presentn_ym: Some("20240229".to_string()),
        ..Default::default()
    };
    assert!(build_query_params(spec, &ok_leap).is_ok());

    for bad_date in ["20230229", "19000229", "20230431", "20231301", "202402"] {
        let q = QueryParams {
            pd_begin_presentn_ym: Some(bad_date.to_string()),
            ..Default::default()
        };
        assert!(
            matches!(
                build_query_params(spec, &q),
                Err(EgroupError::InvalidInput { .. })
            ),
            "expected InvalidInput for {bad_date}"
        );
    }

    let reversed_range = QueryParams {
        pd_begin_presentn_ym: Some("20240510".to_string()),
        pd_end_presentn_ym: Some("20240501".to_string()),
        ..Default::default()
    };
    assert!(matches!(
        build_query_params(spec, &reversed_range),
        Err(EgroupError::InvalidInput { .. })
    ));
}

#[test]
fn validate_identifiers_and_leading_zeros() {
    let aff = OperationId::AffiliationCompSttusList.spec();
    let q = QueryParams {
        presentn_year: Some("202405".to_string()),
        unity_grup_code: Some(" K1000032 ".to_string()),
        jurirno: Some("000111-0003543".to_string()),
        bizrno: Some("012-34-56789".to_string()),
        ..Default::default()
    };
    let built = build_query_params(aff, &q).unwrap();
    assert!(built.contains(&("unityGrupCode", "K1000032".to_string())));
    assert!(built.contains(&("jurirno", "0001110003543".to_string())));
    assert!(built.contains(&("bizrno", "0123456789".to_string())));

    for bad_code in ["K100003", "K10000329", "K100-032"] {
        let bad_q = QueryParams {
            presentn_year: Some("202405".to_string()),
            unity_grup_code: Some(bad_code.to_string()),
            ..Default::default()
        };
        assert!(build_query_params(aff, &bad_q).is_err());
    }

    for bad_jurirno in ["110111000354", "11011100035439", "110111-000354A"] {
        let bad_q = QueryParams {
            presentn_year: Some("202405".to_string()),
            jurirno: Some(bad_jurirno.to_string()),
            ..Default::default()
        };
        assert!(build_query_params(aff, &bad_q).is_err());
    }

    for bad_bizrno in ["123456789", "12345678901", "123-45-6789X"] {
        let bad_q = QueryParams {
            presentn_year: Some("202405".to_string()),
            bizrno: Some(bad_bizrno.to_string()),
            ..Default::default()
        };
        assert!(build_query_params(aff, &bad_q).is_err());
    }

    let public_ym = OperationId::PublicYmList.spec();
    for ok_job in ["0001", "0003"] {
        let ok_q = QueryParams {
            job_se_code: Some(ok_job.to_string()),
            ..Default::default()
        };
        assert!(build_query_params(public_ym, &ok_q).is_ok());
    }
    let bad_job_q = QueryParams {
        job_se_code: Some("0002".to_string()),
        ..Default::default()
    };
    assert!(build_query_params(public_ym, &bad_job_q).is_err());
}

#[test]
fn validate_pagination_bounds_and_unsupported_params() {
    let sttus = OperationId::AppnGroupSttusList.spec();

    assert!(
        build_query_params(
            sttus,
            &QueryParams {
                page_no: 0,
                presentn_year: Some("202405".to_string()),
                ..Default::default()
            }
        )
        .is_err()
    );

    assert!(
        build_query_params(
            sttus,
            &QueryParams {
                num_of_rows: 0,
                presentn_year: Some("202405".to_string()),
                ..Default::default()
            }
        )
        .is_err()
    );

    assert!(
        build_query_params(
            sttus,
            &QueryParams {
                num_of_rows: 1001,
                presentn_year: Some("202405".to_string()),
                ..Default::default()
            }
        )
        .is_err()
    );

    let min_max_ok = build_query_params(
        sttus,
        &QueryParams {
            page_no: 1,
            num_of_rows: 1000,
            presentn_year: Some("202405".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !min_max_ok
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("serviceKey"))
    );

    // Unsupported parameter for appnGroupSttusListApi
    assert!(
        build_query_params(
            sttus,
            &QueryParams {
                presentn_year: Some("202405".to_string()),
                jurirno: Some("1101110003543".to_string()),
                ..Default::default()
            }
        )
        .is_err()
    );

    // Missing required parameter
    assert!(build_query_params(sttus, &QueryParams::default()).is_err());
}

#[test]
fn secret_string_masks_debug_and_display_and_rejects_empty_control() {
    let secret = SecretString::new("  SYNTH_KEY_123  ").unwrap();
    assert_eq!(secret.expose_secret(), "SYNTH_KEY_123");
    assert_eq!(format!("{secret:?}"), "[REDACTED]");
    assert_eq!(format!("{secret}"), "[REDACTED]");

    for invalid in ["", "   ", "abc\ndef", "abc\n", "abc\r", "abc\0def"] {
        assert!(
            SecretString::new(invalid).is_err(),
            "expected rejection for invalid key"
        );
    }
}

#[test]
fn env_key_loader_priority_trim_and_fallback() {
    let mut env_map = BTreeMap::new();
    env_map.insert("EGROUP_API_KEY", "  PRIMARY_KEY  ");
    env_map.insert("DATA_GO_KR_API_KEY", "FALLBACK_KEY");
    let loaded = load_ftc_api_key_with(|k| env_map.get(k).map(|v| (*v).to_string())).unwrap();
    assert_eq!(loaded.expose_secret(), "PRIMARY_KEY");

    let mut fallback_map = BTreeMap::new();
    fallback_map.insert("EGROUP_API_KEY", "   ");
    fallback_map.insert("DATA_GO_KR_API_KEY", "  FALLBACK_KEY ");
    let fallback_loaded =
        load_ftc_api_key_with(|k| fallback_map.get(k).map(|v| (*v).to_string())).unwrap();
    assert_eq!(fallback_loaded.expose_secret(), "FALLBACK_KEY");

    let empty_err = load_ftc_api_key_with(|_| None).unwrap_err();
    assert!(matches!(empty_err, EgroupError::MissingApiKey { .. }));

    let mut dart_map = BTreeMap::new();
    dart_map.insert("DART_API_KEY", "DART_PRIMARY");
    dart_map.insert("OPENDART_API_KEY", "DART_FALLBACK");
    let dart_loaded =
        load_opendart_api_key_with(|k| dart_map.get(k).map(|v| (*v).to_string())).unwrap();
    assert_eq!(dart_loaded.unwrap().expose_secret(), "DART_PRIMARY");

    assert!(load_opendart_api_key_with(|_| None).unwrap().is_none());
}

#[test]
fn redact_secrets_handles_raw_encoded_and_unpassed_query_params() {
    let secret = SecretString::new("SYNTH+KEY/abc==").unwrap();
    let sample = concat!(
        "request failed: https://apis.data.go.kr/1130000/publicYmList/publicYmListApi",
        "?pageNo=1&ServiceKey=SYNTH%2BKEY%2Fabc%3D%3D&other=SYNTH+KEY/abc==",
        " lower=SYNTH%2bKEY%2fabc%3d%3d form=SYNTH%2BKEY%2Fabc%3D%3D",
        " dart=https://opendart.fss.or.kr/api/company.json?crtfc_key=RAW_DART_40CHARS&corp_code=00126380"
    );

    let redacted = redact_secrets(sample, &[&secret]);
    assert!(!redacted.contains("SYNTH+KEY/abc=="));
    assert!(!redacted.contains("SYNTH%2BKEY%2Fabc%3D%3D"));
    assert!(!redacted.contains("SYNTH%2bKEY%2fabc%3d%3d"));
    assert!(!redacted.contains("RAW_DART_40CHARS"));
    assert!(redacted.contains("ServiceKey=[REDACTED]"));
    assert!(redacted.contains("crtfc_key=[REDACTED]"));
    assert!(redacted.contains("corp_code=00126380"));

    // Even when `secrets` slice is empty, query param values must still be stripped and key names kept.
    let no_secret_redacted = redact_secrets(
        "GET https://x.test/api?serviceKey=UNPASSED_SECRET&pageNo=1",
        &[],
    );
    assert_eq!(
        no_secret_redacted,
        "GET https://x.test/api?serviceKey=[REDACTED]&pageNo=1"
    );

    // Short secret must not corrupt protected `serviceKey=[REDACTED]` key name.
    let short_secret = SecretString::new("Key").unwrap();
    let short_redacted = redact_secrets(
        "https://x.test/api?serviceKey=Key&extra=Key",
        &[&short_secret],
    );
    assert_eq!(
        short_redacted,
        "https://x.test/api?serviceKey=[REDACTED]&extra=[REDACTED]"
    );
}

#[test]
fn redact_secrets_handles_rfc3986_unreserved_double_encoded_and_metacharacters() {
    let tilde_slash = SecretString::new("abc~def/ghi").unwrap();
    assert_eq!(
        redact_secrets("token abc~def%2Fghi here", &[&tilde_slash]),
        "token [REDACTED] here"
    );
    assert_eq!(
        redact_secrets("token abc~def%2fghi here", &[&tilde_slash]),
        "token [REDACTED] here"
    );
    assert_eq!(
        redact_secrets("token abc~def%252Fghi here", &[&tilde_slash]),
        "token [REDACTED] here"
    );
    assert_eq!(
        redact_secrets("token abc%7Edef%252Fghi here", &[&tilde_slash]),
        "token [REDACTED] here"
    );

    let hyphen_space = SecretString::new("abc-def ghi").unwrap();
    assert_eq!(
        redact_secrets("token abc-def%20ghi here", &[&hyphen_space]),
        "token [REDACTED] here"
    );
    assert_eq!(
        redact_secrets("token abc-def%2520ghi here", &[&hyphen_space]),
        "token [REDACTED] here"
    );

    let metachars = SecretString::new(r"a+b/c=d?e&f*g(h)[i].\^$|").unwrap();
    assert_eq!(
        redact_secrets(
            "upper=a%2Bb%2Fc%3Dd%3Fe%26f%2Ag%28h%29%5Bi%5D.%5C%5E%24%7C!",
            &[&metachars],
        ),
        "upper=[REDACTED]!"
    );
    assert_eq!(
        redact_secrets(
            "lower=a%2bb%2fc%3dd%3fe%26f%2ag%28h%29%5bi%5d.%5c%5e%24%7c!",
            &[&metachars],
        ),
        "lower=[REDACTED]!"
    );
}

#[test]
fn redact_secrets_masks_unpassed_params_after_colon_and_equals() {
    assert_eq!(
        redact_secrets("error:serviceKey=UNPASSED_SECRET&pageNo=1", &[]),
        "error:serviceKey=[REDACTED]&pageNo=1"
    );
    assert_eq!(
        redact_secrets("error:ServiceKey=UNPASSED_SECRET&pageNo=1", &[]),
        "error:ServiceKey=[REDACTED]&pageNo=1"
    );
    assert_eq!(
        redact_secrets("url=crtfc_key=UNPASSED_SECRET&corp=1", &[]),
        "url=crtfc_key=[REDACTED]&corp=1"
    );
    assert_eq!(
        redact_secrets("prefix:crtfc_key=UNPASSED_SECRET", &[]),
        "prefix:crtfc_key=[REDACTED]"
    );
    assert_eq!(
        redact_secrets("key=serviceKey=UNPASSED_SECRET&x=1", &[]),
        "key=serviceKey=[REDACTED]&x=1"
    );
    // Non-boundary identifier characters must not trigger false matches.
    assert_eq!(
        redact_secrets("my_serviceKey=KEEP_ME&pageNo=1", &[]),
        "my_serviceKey=KEEP_ME&pageNo=1"
    );
}

#[tokio::test]
async fn reqwest_error_never_leaks_synthetic_secret() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);

    let base_url = Url::parse(&format!("http://{addr}")).unwrap();
    let client = EgroupHttpClient::new_loopback_for_tests(
        base_url.clone(),
        ClientConfig {
            timeout: Duration::from_secs(2),
            connect_timeout: Duration::from_secs(2),
            max_response_bytes: 1024 * 1024,
        },
    )
    .unwrap();

    let synthetic_secret = SecretString::new("SYNTHETIC_LEAK_TEST_KEY+123==").unwrap();
    let spec = OperationId::PublicYmList.spec();
    let err = client
        .fetch_operation(
            spec,
            &[("pageNo", "1".to_string()), ("numOfRows", "10".to_string())],
            &synthetic_secret,
        )
        .await
        .unwrap_err();

    let disp = format!("{err}");
    let dbg = format!("{err:?}");
    for text in [&disp, &dbg] {
        assert!(!text.contains("SYNTHETIC_LEAK_TEST_KEY+123=="));
        assert!(!text.contains("SYNTHETIC_LEAK_TEST_KEY%2B123%3D%3D"));
        assert!(!text.contains("ServiceKey="));
        assert!(!text.contains("serviceKey="));
    }
    assert!(matches!(err, EgroupError::Network(_)));
}

#[test]
fn safe_path_allows_existing_and_nonexistent_nested_leaf() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let existing = root.join("existing.txt");
    std::fs::write(&existing, b"ok").unwrap();

    let resolved_existing = validate_safe_path(root, Path::new("existing.txt")).unwrap();
    let canonical_root = std::fs::canonicalize(root).unwrap();
    assert!(resolved_existing.starts_with(&canonical_root));
    assert!(resolved_existing.ends_with("existing.txt"));

    let resolved_nested =
        validate_safe_path(root, Path::new("raw/publicYmListApi/page1.xml")).unwrap();
    assert!(resolved_nested.starts_with(&canonical_root));
    assert!(resolved_nested.ends_with(Path::new("raw").join("publicYmListApi").join("page1.xml")));
}

#[test]
fn safe_path_rejects_traversal_nul_unc_and_ads() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let outside = tempdir().unwrap();

    let bad_inputs = [
        "",
        "../x",
        "a/../../x",
        r"a\..\../x",
        "bad\0.xml",
        r"\\server\share\x",
        r"\\.\COM1",
        "C:relative.txt",
        r"\root_rel.txt",
        "file.txt:ads",
    ];

    for bad in bad_inputs {
        let err = validate_safe_path(root, Path::new(bad)).unwrap_err();
        assert!(
            matches!(err, EgroupError::PathViolation { .. }),
            "expected PathViolation for {bad:?}, got {err:?}"
        );
    }

    let outside_file = outside.path().join("outside.xml");
    let err = validate_safe_path(root, &outside_file).unwrap_err();
    assert!(matches!(err, EgroupError::PathViolation { .. }));
}

#[cfg(windows)]
#[test]
fn safe_path_rejects_verbatim_dotdot_literal_and_allows_valid_verbatim_nested() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let canonical_root = std::fs::canonicalize(root).unwrap();
    let root_str = canonical_root.to_string_lossy();
    assert!(
        root_str.starts_with(r"\\?\"),
        "expected Windows canonicalize to return verbatim path, got {root_str}"
    );

    let valid_nested = format!(r"{root_str}\sub\file.xml");
    let resolved = validate_safe_path(root, Path::new(&valid_nested)).unwrap();
    assert!(resolved.starts_with(&canonical_root));
    assert!(resolved.ends_with(Path::new("sub").join("file.xml")));

    for bad_verbatim in [
        format!(r"{root_str}\..\cache_evil\x.xml"),
        format!(r"{root_str}/../cache_evil/x.xml"),
        format!(r"{root_str}\sub\..\file.xml"),
    ] {
        let err = validate_safe_path(root, Path::new(&bad_verbatim)).unwrap_err();
        assert!(
            matches!(err, EgroupError::PathViolation { .. }),
            "expected PathViolation for {bad_verbatim:?}, got {err:?}"
        );
    }
}

#[test]
fn safe_path_rejects_symlink_and_dangling_symlink_escape() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let outside = tempdir().unwrap();
    let outside_file = outside.path().join("secret.txt");
    std::fs::write(&outside_file, b"outside").unwrap();
    let dangling_target = outside.path().join("does_not_exist.txt");

    let escape_link = root.join("escape_link.txt");
    let dangling_link = root.join("dangling_link.txt");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_file, &escape_link).unwrap();
        std::os::unix::fs::symlink(&dangling_target, &dangling_link).unwrap();
    }

    #[cfg(windows)]
    {
        match std::os::windows::fs::symlink_file(&outside_file, &escape_link) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                // Unprivileged Windows environments without Developer Mode cannot create symlinks.
                return;
            }
            Err(e) => panic!("unexpected symlink_file error: {e}"),
        }
        std::os::windows::fs::symlink_file(&dangling_target, &dangling_link).unwrap();
    }

    assert!(matches!(
        validate_safe_path(root, Path::new("escape_link.txt")),
        Err(EgroupError::PathViolation { .. })
    ));
    assert!(matches!(
        validate_safe_path(root, Path::new("dangling_link.txt")),
        Err(EgroupError::PathViolation { .. })
    ));
}

#[test]
fn validate_endpoint_url_production_vs_loopback() {
    let ok_ftc =
        Url::parse("https://apis.data.go.kr/1130000/publicYmList/publicYmListApi").unwrap();
    assert!(validate_endpoint_url(&ok_ftc, FTC_ALLOWED_HOSTS, false).is_ok());

    let ok_dart = Url::parse("https://opendart.fss.or.kr/api/company.json").unwrap();
    assert!(validate_endpoint_url(&ok_dart, OPENDART_ALLOWED_HOSTS, false).is_ok());

    let http_prod =
        Url::parse("http://apis.data.go.kr/1130000/publicYmList/publicYmListApi").unwrap();
    assert!(matches!(
        validate_endpoint_url(&http_prod, FTC_ALLOWED_HOSTS, false),
        Err(EgroupError::InsecureScheme)
    ));

    for bad_host_url in [
        "https://evil.com/1130000/publicYmList/publicYmListApi",
        "https://apis.data.go.kr@evil.com/1130000/publicYmList/publicYmListApi",
        "https://apis.data.go.kr:8443/1130000/publicYmList/publicYmListApi",
    ] {
        let u = Url::parse(bad_host_url).unwrap();
        assert!(
            matches!(
                validate_endpoint_url(&u, FTC_ALLOWED_HOSTS, false),
                Err(EgroupError::DisallowedHost { .. })
            ),
            "expected DisallowedHost for {bad_host_url}"
        );
    }

    let loopback = Url::parse("http://127.0.0.1:8080/test").unwrap();
    assert!(matches!(
        validate_endpoint_url(&loopback, FTC_ALLOWED_HOSTS, false),
        Err(EgroupError::InsecureScheme)
    ));
    assert!(validate_endpoint_url(&loopback, FTC_ALLOWED_HOSTS, true).is_ok());

    for ok_loopback in ["http://[::1]:8080/test", "http://localhost:8080/test"] {
        let u = Url::parse(ok_loopback).unwrap();
        assert!(validate_endpoint_url(&u, FTC_ALLOWED_HOSTS, true).is_ok());
    }

    let non_loopback_http = Url::parse("http://192.0.2.1:8080/test").unwrap();
    assert!(matches!(
        validate_endpoint_url(&non_loopback_http, FTC_ALLOWED_HOSTS, true),
        Err(EgroupError::InsecureScheme)
    ));
}

async fn read_http_request_head(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).await.unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test]
async fn client_loopback_success_and_query_injection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let req_head = read_http_request_head(&mut stream).await;
        let body = "<publicYmList><resultCode>00</resultCode></publicYmList>";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(resp.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
        req_head
    });

    let base_url = Url::parse(&format!("http://{addr}")).unwrap();
    let client =
        EgroupHttpClient::new_loopback_for_tests(base_url, ClientConfig::default()).unwrap();
    let secret = SecretString::new("SYNTH+SECRET==").unwrap();
    let spec = OperationId::PublicYmList.spec();
    let params = build_query_params(
        spec,
        &QueryParams {
            page_no: 1,
            num_of_rows: 10,
            job_se_code: Some("0001".to_string()),
            ..Default::default()
        },
    )
    .unwrap();

    let payload = client
        .fetch_operation(spec, &params, &secret)
        .await
        .unwrap();
    assert_eq!(payload.status, 200);
    assert_eq!(payload.content_type.as_deref(), Some("application/xml"));
    assert_eq!(
        String::from_utf8_lossy(&payload.body),
        "<publicYmList><resultCode>00</resultCode></publicYmList>"
    );

    let captured_req = server.await.unwrap();
    let first_line = captured_req.lines().next().unwrap();
    assert!(first_line.starts_with("GET /publicYmList/publicYmListApi?"));
    assert!(first_line.contains("pageNo=1"));
    assert!(first_line.contains("numOfRows=10"));
    assert!(first_line.contains("jobSeCode=0001"));
    assert!(first_line.contains("ServiceKey=SYNTH%2BSECRET%3D%3D"));
}

#[tokio::test]
async fn client_blocks_http_302_redirect_without_following() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hit_count = Arc::new(AtomicUsize::new(0));
    let hit_count_srv = Arc::clone(&hit_count);

    let server = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            hit_count_srv.fetch_add(1, Ordering::SeqCst);
            let _ = read_http_request_head(&mut stream).await;
            let resp = "HTTP/1.1 302 Found\r\nLocation: https://evil.com/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(resp.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
        }
    });

    let base_url = Url::parse(&format!("http://{addr}")).unwrap();
    let client =
        EgroupHttpClient::new_loopback_for_tests(base_url, ClientConfig::default()).unwrap();
    let secret = SecretString::new("SYNTH_KEY").unwrap();
    let err = client
        .fetch_operation(OperationId::PublicYmList.spec(), &[], &secret)
        .await
        .unwrap_err();

    assert!(matches!(err, EgroupError::RedirectBlocked));
    server.await.unwrap();
    assert_eq!(hit_count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn client_rejects_disallowed_host_without_network_call() {
    let prod_client = EgroupHttpClient::new_ftc(ClientConfig::default()).unwrap();
    let evil_url = Url::parse("https://evil.com/1130000/publicYmList/publicYmListApi").unwrap();
    let secret = SecretString::new("SYNTH_KEY").unwrap();

    let err = prod_client
        .get_with_secret(&evil_url, &[], Some(("ServiceKey", &secret)))
        .await
        .unwrap_err();
    assert!(matches!(err, EgroupError::DisallowedHost { .. }));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = Url::parse(&format!("http://{addr}")).unwrap();
    let loopback_client =
        EgroupHttpClient::new_loopback_for_tests(base_url, ClientConfig::default()).unwrap();
    let other_loopback = Url::parse("http://localhost:9999/other").unwrap();
    let err2 = loopback_client
        .get_with_secret(&other_loopback, &[], None)
        .await
        .unwrap_err();
    assert!(matches!(err2, EgroupError::DisallowedHost { .. }));
}

#[tokio::test]
async fn client_rejects_oversized_content_length_and_chunked_stream() {
    // (a) Oversized Content-Length header
    let listener1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap();
    let srv1 = tokio::spawn(async move {
        let (mut stream, _) = listener1.accept().await.unwrap();
        let _ = read_http_request_head(&mut stream).await;
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\n";
        stream.write_all(resp.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
    });

    let client1 = EgroupHttpClient::new_loopback_for_tests(
        Url::parse(&format!("http://{addr1}")).unwrap(),
        ClientConfig {
            max_response_bytes: 128,
            ..Default::default()
        },
    )
    .unwrap();
    let secret = SecretString::new("SYNTH_KEY").unwrap();
    let err1 = client1
        .fetch_operation(OperationId::PublicYmList.spec(), &[], &secret)
        .await
        .unwrap_err();
    assert!(matches!(
        err1,
        EgroupError::ResponseTooLarge {
            limit: 128,
            actual: 500
        }
    ));
    srv1.await.unwrap();

    // (b) Oversized Transfer-Encoding: chunked stream without Content-Length
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let srv2 = tokio::spawn(async move {
        let (mut stream, _) = listener2.accept().await.unwrap();
        let _ = read_http_request_head(&mut stream).await;
        let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes()).await;

        let chunk_payload = vec![b'A'; 64];
        let chunk_header = format!("{:x}\r\n", chunk_payload.len());
        for _ in 0..8 {
            if stream.write_all(chunk_header.as_bytes()).await.is_err() {
                break;
            }
            if stream.write_all(&chunk_payload).await.is_err() {
                break;
            }
            if stream.write_all(b"\r\n").await.is_err() {
                break;
            }
        }
        let _ = stream.write_all(b"0\r\n\r\n").await;
        let _ = stream.shutdown().await;
    });

    let client2 = EgroupHttpClient::new_loopback_for_tests(
        Url::parse(&format!("http://{addr2}")).unwrap(),
        ClientConfig {
            max_response_bytes: 128,
            ..Default::default()
        },
    )
    .unwrap();
    let err2 = client2
        .fetch_operation(OperationId::PublicYmList.spec(), &[], &secret)
        .await
        .unwrap_err();
    assert!(matches!(
        err2,
        EgroupError::ResponseTooLarge { limit: 128, .. }
    ));
    srv2.await.unwrap();
}

#[tokio::test]
async fn transport_selection_scopes_native_tls_to_opendart_and_preserves_ftc_rustls() {
    let ftc = EgroupHttpClient::new_ftc(ClientConfig::default()).unwrap();
    assert_eq!(ftc.tls_backend(), TlsBackendKind::Rustls);
    assert_eq!(ftc.base_url().as_str(), FTC_API_BASE_URL);

    let opendart = EgroupHttpClient::new_opendart(ClientConfig::default()).unwrap();
    assert_eq!(opendart.tls_backend(), TlsBackendKind::NativeTls);
    assert_eq!(opendart.base_url().as_str(), OPENDART_API_BASE_URL);

    let opendart_client =
        OpenDartClient::from_env_with_key_lookup(ClientConfig::default(), |name| {
            (name == "DART_API_KEY").then(|| "SYNTH_DART_40_CHAR_TOKEN_0123456789ABCDE".to_string())
        })
        .unwrap();
    #[cfg(not(feature = "test-loopback"))]
    assert_eq!(
        opendart_client.http_client().tls_backend(),
        TlsBackendKind::NativeTls
    );

    let loopback = EgroupHttpClient::new_loopback_for_tests(
        Url::parse("http://127.0.0.1:8080").unwrap(),
        ClientConfig::default(),
    )
    .unwrap();
    assert_eq!(loopback.tls_backend(), TlsBackendKind::Rustls);

    #[cfg(feature = "test-loopback")]
    {
        use korea_egroup_mcp::{TEST_FTC_BASE_URL_ENV, TEST_OPENDART_BASE_URL_ENV};
        let ftc_default = EgroupHttpClient::from_env_or_default_with(
            TEST_FTC_BASE_URL_ENV,
            FTC_API_BASE_URL,
            FTC_ALLOWED_HOSTS,
            ClientConfig::default(),
            |_| None,
        )
        .unwrap();
        assert_eq!(ftc_default.tls_backend(), TlsBackendKind::Rustls);

        let dart_default = EgroupHttpClient::from_env_or_default_with(
            TEST_OPENDART_BASE_URL_ENV,
            OPENDART_API_BASE_URL,
            OPENDART_ALLOWED_HOSTS,
            ClientConfig::default(),
            |_| None,
        )
        .unwrap();
        assert_eq!(dart_default.tls_backend(), TlsBackendKind::NativeTls);
        let _ = &opendart_client;
    }

    // Cross-host and scheme boundaries remain strictly enforced for both backends.
    let secret = SecretString::new("SYNTH_CROSS_HOST_KEY").unwrap();
    let ftc_to_dart = ftc
        .get_with_secret(
            &Url::parse("https://opendart.fss.or.kr/api/company.json").unwrap(),
            &[("corp_code", "00126380".to_string())],
            Some(("crtfc_key", &secret)),
        )
        .await
        .unwrap_err();
    assert!(matches!(ftc_to_dart, EgroupError::DisallowedHost { .. }));

    let dart_to_ftc = opendart
        .get_with_secret(
            &Url::parse("https://apis.data.go.kr/1130000/publicYmList/publicYmListApi").unwrap(),
            &[],
            Some(("ServiceKey", &secret)),
        )
        .await
        .unwrap_err();
    assert!(matches!(dart_to_ftc, EgroupError::DisallowedHost { .. }));

    let dart_http = opendart
        .get_with_secret(
            &Url::parse("http://opendart.fss.or.kr/api/company.json").unwrap(),
            &[],
            Some(("crtfc_key", &secret)),
        )
        .await
        .unwrap_err();
    assert!(matches!(dart_http, EgroupError::InsecureScheme));

    let dart_non_443 = opendart
        .get_with_secret(
            &Url::parse("https://opendart.fss.or.kr:8443/api/company.json").unwrap(),
            &[],
            Some(("crtfc_key", &secret)),
        )
        .await
        .unwrap_err();
    assert!(matches!(dart_non_443, EgroupError::DisallowedHost { .. }));
}

#[tokio::test]
async fn reqwest_error_preserves_sanitized_classification_without_urls_or_secrets() {
    // (a) Connect failure classification + zero URL/secret leakage
    let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);

    let connect_client = EgroupHttpClient::new_loopback_for_tests(
        Url::parse(&format!("http://{closed_addr}")).unwrap(),
        ClientConfig {
            timeout: Duration::from_secs(10),
            connect_timeout: Duration::from_secs(10),
            max_response_bytes: 1024 * 1024,
        },
    )
    .unwrap();

    let dart_secret = SecretString::new("SYNTH_DART_SECRET_KEY+abc/123==").unwrap();
    let connect_endpoint = Url::parse(&format!("http://{closed_addr}/api/company.json")).unwrap();
    let connect_err = connect_client
        .get_with_secret(
            &connect_endpoint,
            &[("corp_code", "00000001".to_string())],
            Some(("crtfc_key", &dart_secret)),
        )
        .await
        .unwrap_err();

    let connect_msg = match &connect_err {
        EgroupError::Network(msg) => msg.clone(),
        other => panic!("expected Network error, got {other:?}"),
    };
    assert!(
        connect_msg.contains("[connect]"),
        "expected [connect] classification in sanitized error, got: {connect_msg}"
    );
    for forbidden in [
        "SYNTH_DART_SECRET_KEY+abc/123==",
        "SYNTH_DART_SECRET_KEY%2Babc%2F123%3D%3D",
        "crtfc_key=",
        "http://",
        "company.json",
    ] {
        assert!(
            !connect_msg.contains(forbidden),
            "sanitized connect error leaked '{forbidden}': {connect_msg}"
        );
    }

    // (b) Timeout failure classification + zero URL/secret leakage
    let stall_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stall_addr = stall_listener.local_addr().unwrap();
    let stall_srv = tokio::spawn(async move {
        if let Ok((mut stream, _)) = stall_listener.accept().await {
            let _ = read_http_request_head(&mut stream).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });

    let timeout_client = EgroupHttpClient::new_loopback_for_tests(
        Url::parse(&format!("http://{stall_addr}")).unwrap(),
        ClientConfig {
            timeout: Duration::from_millis(120),
            connect_timeout: Duration::from_secs(2),
            max_response_bytes: 1024 * 1024,
        },
    )
    .unwrap();
    let timeout_endpoint = Url::parse(&format!("http://{stall_addr}/api/company.json")).unwrap();
    let timeout_err = timeout_client
        .get_with_secret(
            &timeout_endpoint,
            &[("corp_code", "00000001".to_string())],
            Some(("crtfc_key", &dart_secret)),
        )
        .await
        .unwrap_err();
    let _ = stall_srv.await;

    let timeout_msg = match &timeout_err {
        EgroupError::Network(msg) => msg.clone(),
        other => panic!("expected Network timeout error, got {other:?}"),
    };
    assert!(
        timeout_msg.contains("[timeout]"),
        "expected [timeout] classification in sanitized error, got: {timeout_msg}"
    );
    for forbidden in [
        "SYNTH_DART_SECRET_KEY+abc/123==",
        "SYNTH_DART_SECRET_KEY%2Babc%2F123%3D%3D",
        "crtfc_key=",
        "http://",
        "company.json",
    ] {
        assert!(
            !timeout_msg.contains(forbidden),
            "sanitized timeout error leaked '{forbidden}': {timeout_msg}"
        );
    }
}
