use korea_egroup_mcp::registry::OperationId;
use korea_egroup_mcp::{
    CacheConfig, CacheStore, ClientConfig, EgroupError, EgroupHttpClient, FetchBudget,
    FetchOptions, HttpResponsePayload, ManifestEntry, PublicYmEntry, QueryParams, SecretString,
    XmlEnvelopeKind, XmlParseLimits, all_operations, check_ym_freshness, fetch_all_pages,
    fetch_public_ym, is_pre_percent_encoded, parse_ftc_response, parse_ftc_response_with_secrets,
    parse_korean_decimal, redact_secrets, resolve_cache_dir_with, sha256_hex,
};
#[cfg(feature = "test-loopback")]
use korea_egroup_mcp::{FTC_ALLOWED_HOSTS, FTC_API_BASE_URL, TEST_FTC_BASE_URL_ENV};
use rust_decimal::Decimal;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
#[cfg(not(feature = "test-loopback"))]
use url::Url;

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("e2e")
}

fn read_fixture(rel: &str) -> Vec<u8> {
    let path = fixtures_root().join(rel);
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("failed to read fixture {}: {e}", path.display()))
}

fn read_dummy_credentials() -> serde_json::Value {
    let bytes = read_fixture("security/dummy_credentials.json");
    serde_json::from_slice(&bytes).expect("valid dummy_credentials.json")
}

#[derive(Debug, Clone)]
struct RecordedHttpRequest {
    method: String,
    path: String,
    raw_query: String,
}

#[derive(Debug, Clone)]
struct MockReply {
    status: u16,
    content_type: String,
    body: Vec<u8>,
}

impl MockReply {
    fn xml_200(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: "application/xml; charset=UTF-8".to_string(),
            body,
        }
    }
}

async fn spawn_mock_server(
    replies: Vec<MockReply>,
) -> (String, Arc<Mutex<Vec<RecordedHttpRequest>>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback listener");
    let addr = listener.local_addr().expect("local addr");
    let base_url = format!("http://{addr}");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_clone = Arc::clone(&recorded);
    let queue = Arc::new(Mutex::new(replies));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let recorded_req = Arc::clone(&recorded_clone);
            let queue_ref = Arc::clone(&queue);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let n = match socket.read(&mut buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_text.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let target = parts.next().unwrap_or("/");
                let (path, raw_query) = match target.split_once('?') {
                    Some((p, q)) => (p.to_string(), q.to_string()),
                    None => (target.to_string(), String::new()),
                };

                recorded_req
                    .lock()
                    .expect("lock recorded")
                    .push(RecordedHttpRequest {
                        method,
                        path,
                        raw_query,
                    });

                let reply = {
                    let mut guard = queue_ref.lock().expect("lock queue");
                    if guard.is_empty() {
                        MockReply {
                            status: 500,
                            content_type: "text/plain".to_string(),
                            body: b"mock queue exhausted".to_vec(),
                        }
                    } else {
                        guard.remove(0)
                    }
                };

                let reason = match reply.status {
                    200 => "OK",
                    400 => "Bad Request",
                    401 => "Unauthorized",
                    403 => "Forbidden",
                    500 => "Internal Server Error",
                    _ => "Status",
                };
                let header = format!(
                    "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.status,
                    reply.content_type,
                    reply.body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&reply.body).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (base_url, recorded)
}

fn make_loopback_client(base_url: &str) -> EgroupHttpClient {
    #[cfg(feature = "test-loopback")]
    {
        EgroupHttpClient::from_env_or_default_with(
            TEST_FTC_BASE_URL_ENV,
            FTC_API_BASE_URL,
            FTC_ALLOWED_HOSTS,
            ClientConfig::default(),
            |name| {
                if name == TEST_FTC_BASE_URL_ENV {
                    Some(base_url.to_string())
                } else {
                    None
                }
            },
        )
        .expect("loopback client")
    }
    #[cfg(not(feature = "test-loopback"))]
    {
        let parsed = Url::parse(base_url).expect("valid loopback url");
        EgroupHttpClient::new_loopback_for_tests(parsed, ClientConfig::default())
            .expect("loopback client")
    }
}

#[test]
fn group1_all_16_flat_and_wrapper_and_standard_envelopes_parse_cleanly() {
    let fixture_stems = [
        (OperationId::PublicYmList, "01_publicYmList"),
        (OperationId::AppnGroupSttusList, "02_appnGroupSttusList"),
        (OperationId::AppnGroupAssetsList, "03_appnGroupAssetsList"),
        (OperationId::AppnGroupAffiList, "04_appnGroupAffiList"),
        (
            OperationId::AffiliationCompSttusList,
            "05_affiliationCompSttusList",
        ),
        (OperationId::FinanceCompSttusList, "06_financeCompSttusList"),
        (
            OperationId::ExecutiveCompSttusList,
            "07_executiveCompSttusList",
        ),
        (
            OperationId::StockholderCompSttusList,
            "08_stockholderCompSttusList",
        ),
        (
            OperationId::TypeOfBusinessCompSttusList,
            "09_typeOfBusinessCompSttusList",
        ),
        (
            OperationId::TyAssetsRentDelngDtlsList,
            "10_tyAssetsRentDelngDtlsList",
        ),
        (
            OperationId::GrupRotatInvstmntList,
            "11_grupRotatInvstmntList",
        ),
        (OperationId::SllInnerQotaList, "12_sllInnerQotaList"),
        (
            OperationId::InnerQotaEqltrmCmprUnityList,
            "13_innerQotaEqltrmCmprUnityList",
        ),
        (
            OperationId::InnerQotaEqltrmCmprAssetsList,
            "14_innerQotaEqltrmCmprAssetsList",
        ),
        (
            OperationId::HoldingGenFinCompSttusList,
            "15_holdingGenFinCompSttusList",
        ),
        (
            OperationId::HoldingProgCompStusList,
            "16_holdingProgCompStusList",
        ),
    ];

    assert_eq!(fixture_stems.len(), all_operations().len());
    let limits = XmlParseLimits::default();

    for (op_id, stem) in fixture_stems {
        let spec = op_id.spec();
        let flat_payload = HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml".to_string()),
            body: read_fixture(&format!("ftc/flat/{stem}.xml")),
        };
        let wrapper_payload = HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml".to_string()),
            body: read_fixture(&format!("ftc/wrapper/{stem}_response.xml")),
        };

        let flat_page = parse_ftc_response(&flat_payload, spec, &limits)
            .unwrap_or_else(|e| panic!("flat parse failed for {stem}: {e}"));
        let wrapper_page = parse_ftc_response(&wrapper_payload, spec, &limits)
            .unwrap_or_else(|e| panic!("wrapper parse failed for {stem}: {e}"));

        assert_eq!(flat_page.raw_format, XmlEnvelopeKind::FlatOperationRoot);
        assert_eq!(wrapper_page.raw_format, XmlEnvelopeKind::ResponseFlat);
        assert_eq!(flat_page.header.result_code, "00");
        assert_eq!(wrapper_page.header.result_code, "00");
        assert!(!flat_page.items.is_empty(), "{stem} should have items");
        assert!(
            !wrapper_page.items.is_empty(),
            "{stem} wrapper should have items"
        );
        let flat_keys: Vec<&String> = flat_page.items[0].keys().collect();
        let wrapper_keys: Vec<&String> = wrapper_page.items[0].keys().collect();
        assert_eq!(flat_keys, wrapper_keys, "schema mismatch for {stem}");
        assert_eq!(flat_page.items[0], wrapper_page.items[0]);
    }

    // Standard <response><header><body><items><item>...</item></items></body></response>
    let std_payload = HttpResponsePayload {
        status: 200,
        content_type: Some("application/xml".to_string()),
        body: read_fixture("ftc/wrapper/standard_header_body_items_appnGroupSttus.xml"),
    };
    let std_page = parse_ftc_response(
        &std_payload,
        OperationId::AppnGroupSttusList.spec(),
        &limits,
    )
    .expect("standard header/body/items parse");
    assert_eq!(
        std_page.raw_format,
        XmlEnvelopeKind::ResponseHeaderBodyItems
    );
    assert_eq!(std_page.header.result_code, "00");
    assert_eq!(std_page.header.total_count, Some(1));
    assert_eq!(std_page.items.len(), 1);
    assert_eq!(
        std_page.items[0].get("unityGrupCode").map(String::as_str),
        Some("K9000001")
    );

    // Op 16 accepts both <holdingProgCompStusList> (single t) and <holdingProgCompSttusList> (double t)
    let double_t_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<holdingProgCompSttusList>
  <numOfRows>10</numOfRows><pageNo>1</pageNo><resultCode>00</resultCode><resultMsg>SUCCESS</resultMsg><totalCount>1</totalCount>
  <holdingProgCompSttus><unityGrupNm>가상샘플그룹</unityGrupNm><cdpnyNm>(주)합성자회사</cdpnyNm></holdingProgCompSttus>
</holdingProgCompSttusList>"#;
    let op16_double_t = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: None,
            body: double_t_xml.as_bytes().to_vec(),
        },
        OperationId::HoldingProgCompStusList.spec(),
        &limits,
    )
    .expect("op 16 double-t root accepted");
    assert_eq!(op16_double_t.items.len(), 1);
}

#[test]
fn group2_euc_kr_cp949_decoding_and_corrupt_bytes_rejection() {
    let limits = XmlParseLimits::default();

    // 1. EUC-KR / CP949 declared in XML header (both with and without Content-Type)
    let euc_bytes = read_fixture("ftc/edge/euc_kr_cp949_appnGroupSttusList.xml");
    let page_with_ct = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml; charset=EUC-KR".to_string()),
            body: euc_bytes.clone(),
        },
        OperationId::AppnGroupSttusList.spec(),
        &limits,
    )
    .expect("CP949/EUC-KR with Content-Type");
    assert_eq!(page_with_ct.items.len(), 1);
    assert_eq!(
        page_with_ct.items[0].get("unityGrupNm").map(String::as_str),
        Some("합성테스트그룹")
    );

    let page_without_ct = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: None,
            body: euc_bytes,
        },
        OperationId::AppnGroupSttusList.spec(),
        &limits,
    )
    .expect("CP949/EUC-KR via XML declaration");
    assert_eq!(page_with_ct.items, page_without_ct.items);

    // 2. EUC-KR Op 10 with empty tags preserved
    let op10_bytes = read_fixture("ftc/edge/euc_kr_cp949_tyAssetsRentDelngDtlsList.xml");
    let op10_page = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml; charset=CP949".to_string()),
            body: op10_bytes,
        },
        OperationId::TyAssetsRentDelngDtlsList.spec(),
        &limits,
    )
    .expect("CP949 Op 10");
    assert!(!op10_page.items.is_empty());
    assert_eq!(
        op10_page.items[0].get("postpneConfmDe").map(String::as_str),
        Some("")
    );

    // 3. UTF-8 BOM stripped cleanly
    let mut bom_body = vec![0xEF, 0xBB, 0xBF];
    bom_body.extend_from_slice(&read_fixture("ftc/flat/01_publicYmList.xml"));
    let bom_page = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: None,
            body: bom_body,
        },
        OperationId::PublicYmList.spec(),
        &limits,
    )
    .expect("UTF-8 BOM handled");
    assert_eq!(bom_page.items.len(), 2);

    // 4. Corrupt EUC-KR bytes rejected strictly via had_errors
    let corrupt_bytes = read_fixture("ftc/edge/euc_kr_corrupt_bytes.xml");
    let err = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml; charset=EUC-KR".to_string()),
            body: corrupt_bytes,
        },
        OperationId::AppnGroupSttusList.spec(),
        &limits,
    )
    .expect_err("corrupt EUC-KR bytes must fail");
    assert!(matches!(err, EgroupError::XmlParse(_)), "got {err:?}");
}

#[test]
fn group3_four_way_error_classification_and_valid_empty() {
    let limits = XmlParseLimits::default();
    let spec = OperationId::AppnGroupSttusList.spec();
    let secret = SecretString::new("SYNTHETIC_DUMMY_KEY_DO_NOT_USE").unwrap();

    // 1. HTTP 401 missing key -> HttpAuthDenied { status: 401 }
    let mut body_401 = read_fixture("ftc/errors/http_401_missing_key.txt");
    body_401.extend_from_slice(b" serviceKey=SYNTHETIC_DUMMY_KEY_DO_NOT_USE");
    let err_401 = parse_ftc_response_with_secrets(
        &HttpResponsePayload {
            status: 401,
            content_type: Some("text/plain".to_string()),
            body: body_401,
        },
        spec,
        &limits,
        &[&secret],
    )
    .expect_err("401 must fail");
    match &err_401 {
        EgroupError::HttpAuthDenied { status, detail } => {
            assert_eq!(*status, 401);
            assert!(!detail.contains("SYNTHETIC_DUMMY_KEY_DO_NOT_USE"));
            assert!(detail.contains("[REDACTED]"));
        }
        other => panic!("expected HttpAuthDenied 401, got {other:?}"),
    }

    // 2. HTTP 403 unregistered key -> HttpAuthDenied { status: 403 } with reasonCode=30
    let err_403 = parse_ftc_response_with_secrets(
        &HttpResponsePayload {
            status: 403,
            content_type: Some("application/xml".to_string()),
            body: read_fixture("ftc/errors/http_403_unregistered_key_30.xml"),
        },
        spec,
        &limits,
        &[&secret],
    )
    .expect_err("403 must fail");
    match &err_403 {
        EgroupError::HttpAuthDenied { status, detail } => {
            assert_eq!(*status, 403);
            assert!(detail.contains("SERVICE_KEY_IS_NOT_REGISTERED_ERROR"));
            assert!(detail.contains("30"));
        }
        other => panic!("expected HttpAuthDenied 403, got {other:?}"),
    }

    // 3. HTTP 400 Gateway XML error (code 12)
    let err_400 = parse_ftc_response(
        &HttpResponsePayload {
            status: 400,
            content_type: Some("application/xml".to_string()),
            body: read_fixture("ftc/errors/http_400_url_exception_wrong_sttus_12.xml"),
        },
        spec,
        &limits,
    )
    .expect_err("400 gateway error must fail");
    match err_400 {
        EgroupError::GatewayXmlError {
            err_msg,
            reason_code,
            ..
        } => {
            assert_eq!(err_msg, "NO_OPENAPI_SERVICE_ERROR");
            assert_eq!(reason_code.as_deref(), Some("12"));
        }
        other => panic!("expected GatewayXmlError, got {other:?}"),
    }

    // 4. HTTP 200 Gateway XML errors (22 rate limit, 23 per-sec limit)
    for (file, expected_code) in [
        ("ftc/errors/gateway_error_22_rate_limit.xml", "22"),
        ("ftc/errors/gateway_error_23_per_sec_limit.xml", "23"),
    ] {
        let err = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: Some("application/xml".to_string()),
                body: read_fixture(file),
            },
            spec,
            &limits,
        )
        .expect_err("gateway XML error must fail");
        match err {
            EgroupError::GatewayXmlError { reason_code, .. } => {
                assert_eq!(reason_code.as_deref(), Some(expected_code));
            }
            other => panic!("expected GatewayXmlError {expected_code}, got {other:?}"),
        }
    }

    // 5. Service XML errors (10 and 99 without paging tags)
    for (file, expected_code) in [
        ("ftc/errors/service_error_10_invalid_param.xml", "10"),
        ("ftc/errors/service_error_99_unknown.xml", "99"),
    ] {
        let err = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: Some("application/xml".to_string()),
                body: read_fixture(file),
            },
            spec,
            &limits,
        )
        .expect_err("service XML error must fail");
        match err {
            EgroupError::ServiceXmlError { result_code, .. } => {
                assert_eq!(result_code, expected_code);
            }
            other => panic!("expected ServiceXmlError {expected_code}, got {other:?}"),
        }
    }

    // 6. HTTP 200 HTML error page -> XmlParse
    let err_html = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("text/html; charset=UTF-8".to_string()),
            body: read_fixture("ftc/errors/http_200_html_error_page.html"),
        },
        spec,
        &limits,
    )
    .expect_err("HTML must fail");
    assert!(matches!(err_html, EgroupError::XmlParse(_)));

    // 7. Other non-2xx HTTP 500 non-gateway -> error, redacted, never Ok
    let err_500 = parse_ftc_response_with_secrets(
        &HttpResponsePayload {
            status: 500,
            content_type: Some("text/plain".to_string()),
            body: b"upstream error for SYNTHETIC_DUMMY_KEY_DO_NOT_USE".to_vec(),
        },
        spec,
        &limits,
        &[&secret],
    )
    .expect_err("500 must fail");
    assert!(
        !err_500
            .to_string()
            .contains("SYNTHETIC_DUMMY_KEY_DO_NOT_USE")
    );

    // 8. Valid empty (resultCode == "00", totalCount == 0)
    let empty_page = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml".to_string()),
            body: read_fixture("ftc/errors/empty_normal_totalCount_0.xml"),
        },
        spec,
        &limits,
    )
    .expect("valid empty result succeeds");
    assert_eq!(empty_page.header.result_code, "00");
    assert_eq!(empty_page.header.total_count, Some(0));
    assert!(empty_page.items.is_empty());
}

#[test]
fn group4_lossless_strings_omitted_fields_and_parse_korean_decimal() {
    let limits = XmlParseLimits::default();
    let finance_page = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml".to_string()),
            body: read_fixture("ftc/edge/comma_and_leading_zeros_finance.xml"),
        },
        OperationId::FinanceCompSttusList.spec(),
        &limits,
    )
    .expect("finance edge fixture");

    assert_eq!(finance_page.items.len(), 2);
    let row0 = &finance_page.items[0];
    assert_eq!(
        row0.get("jurirno").map(String::as_str),
        Some("0012345678901")
    );
    assert_eq!(row0.get("bizrno").map(String::as_str), Some("0012345678"));
    assert_eq!(row0.get("caplAmount").map(String::as_str), Some("00012345"));
    assert_eq!(
        row0.get("assetsTotamt").map(String::as_str),
        Some("1,234,567")
    );
    assert_eq!(
        row0.get("thstrmNtpfAmount").map(String::as_str),
        Some("-9,876.50")
    );

    let row1 = &finance_page.items[1];
    assert_eq!(row1.get("assetsTotamt").map(String::as_str), Some("N/A"));
    assert_eq!(row1.get("caplTotamt").map(String::as_str), Some(""));
    assert_eq!(row1.get("thstrmNtpfAmount").map(String::as_str), Some("-"));
    assert_eq!(
        row1.get("syntheticExtraTag").map(String::as_str),
        Some("ignored-or-preserved-extra")
    );

    // Self-closing tag & XML entity preservation
    let entity_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<financeCompSttusList>
  <resultCode>00</resultCode><resultMsg>SUCCESS</resultMsg><numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>
  <financeCompSttus><entrprsNm>(주)합성&amp;테스트</entrprsNm><caplTotamt/></financeCompSttus>
</financeCompSttusList>"#;
    let entity_page = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: None,
            body: entity_xml.as_bytes().to_vec(),
        },
        OperationId::FinanceCompSttusList.spec(),
        &limits,
    )
    .expect("entity & self-closing parse");
    assert_eq!(
        entity_page.items[0].get("entrprsNm").map(String::as_str),
        Some("(주)합성&테스트")
    );
    assert_eq!(
        entity_page.items[0].get("caplTotamt").map(String::as_str),
        Some("")
    );

    // Conditional omitted fields
    for (op, rel) in [
        (
            OperationId::AppnGroupAssetsList,
            "ftc/edge/conditional_omitted_fields_assets.xml",
        ),
        (
            OperationId::AffiliationCompSttusList,
            "ftc/edge/conditional_omitted_fields_affiliation.xml",
        ),
        (
            OperationId::HoldingProgCompStusList,
            "ftc/edge/conditional_omitted_fields_holding_prog.xml",
        ),
    ] {
        let p = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: None,
                body: read_fixture(rel),
            },
            op.spec(),
            &limits,
        )
        .unwrap_or_else(|e| panic!("conditional omitted failed for {rel}: {e}"));
        assert!(!p.items.is_empty());
    }

    // parse_korean_decimal behavior
    assert_eq!(
        parse_korean_decimal("1,234,567").unwrap(),
        Some(Decimal::from_str("1234567").unwrap())
    );
    assert_eq!(
        parse_korean_decimal(" -9,876.50 ").unwrap(),
        Some(Decimal::from_str("-9876.50").unwrap())
    );
    assert_eq!(
        parse_korean_decimal("00012345").unwrap(),
        Some(Decimal::from_str("12345").unwrap())
    );
    assert_eq!(parse_korean_decimal("").unwrap(), None);
    assert_eq!(parse_korean_decimal("   ").unwrap(), None);
    assert!(matches!(
        parse_korean_decimal("N/A"),
        Err(EgroupError::InvalidInput { .. })
    ));
    assert!(matches!(
        parse_korean_decimal("-"),
        Err(EgroupError::InvalidInput { .. })
    ));
    assert!(matches!(
        parse_korean_decimal(","),
        Err(EgroupError::InvalidInput { .. })
    ));
}

#[test]
fn group5_xml_size_depth_and_eof_truncation_limits() {
    let default_limits = XmlParseLimits::default();
    let body_2mb = read_fixture("ftc/edge/oversized_xml_2mb.xml");

    // 2MB fixture parses cleanly under default 10 MiB limit
    let ok_2mb = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml".to_string()),
            body: body_2mb.clone(),
        },
        OperationId::AffiliationCompSttusList.spec(),
        &default_limits,
    )
    .expect("2MB fixture parses cleanly under 10 MiB limit");
    assert_eq!(ok_2mb.header.total_count, Some(5296));

    // Rejected before parsing when max_bytes = 65_536
    let tight_limits = XmlParseLimits {
        max_bytes: 65_536,
        max_depth: 64,
    };
    let err_size = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml".to_string()),
            body: body_2mb,
        },
        OperationId::AffiliationCompSttusList.spec(),
        &tight_limits,
    )
    .expect_err("2MB must fail when limit is 64 KiB");
    assert!(matches!(err_size, EgroupError::ResponseTooLarge { .. }));

    // Truncated / unclosed XML fails cleanly
    for (op, rel) in [
        (
            OperationId::AppnGroupSttusList,
            "ftc/edge/malformed_unclosed_xml.xml",
        ),
        (
            OperationId::AffiliationCompSttusList,
            "ftc/edge/page_truncated_incomplete.xml",
        ),
    ] {
        let err = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: None,
                body: read_fixture(rel),
            },
            op.spec(),
            &default_limits,
        )
        .expect_err("unclosed/truncated XML must fail");
        assert!(matches!(err, EgroupError::XmlParse(_)), "got {err:?}");
    }

    // 70-level deep XML fails max_depth = 64
    let mut deep_xml =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><appnGroupSttusList>");
    for i in 0..70 {
        deep_xml.push_str(&format!("<n{i}>"));
    }
    deep_xml.push_str("val");
    for i in (0..70).rev() {
        deep_xml.push_str(&format!("</n{i}>"));
    }
    deep_xml.push_str("<resultCode>00</resultCode></appnGroupSttusList>");
    let err_depth = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: None,
            body: deep_xml.into_bytes(),
        },
        OperationId::AppnGroupSttusList.spec(),
        &default_limits,
    )
    .expect_err("depth 70 > 64 must fail");
    assert!(matches!(err_depth, EgroupError::XmlParse(_)));
}

#[tokio::test]
async fn group6_pagination_multi_page_and_anomalies() {
    let key = SecretString::new("SYNTHETIC_DUMMY_KEY_DO_NOT_USE").unwrap();

    // 1. Clean 2-page aggregation (Op 5 + Op 6)
    let (base_url, recorded) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/page_2_of_2.xml")),
    ])
    .await;
    let client = make_loopback_client(&base_url);
    let query = QueryParams {
        num_of_rows: 2,
        presentn_year: Some("202505".to_string()),
        ..QueryParams::default()
    };
    let result = fetch_all_pages(
        &client,
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect("2-page pagination succeeds");
    assert_eq!(result.pages_fetched, 2);
    assert_eq!(result.reported_total_count, Some(3));
    assert_eq!(result.items.len(), 3);
    assert_eq!(recorded.lock().unwrap().len(), 2);

    let (base_url_fin, _) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/finance_page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/finance_page_2_of_2.xml")),
    ])
    .await;
    let fin_client = make_loopback_client(&base_url_fin);
    let fin_res = fetch_all_pages(
        &fin_client,
        OperationId::FinanceCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect("finance 2-page pagination succeeds");
    assert_eq!(fin_res.items.len(), 3);

    // 2. totalCount mismatch -> PaginationAnomaly
    let (base_tc, _) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/page_2_total_count_mismatch.xml")),
    ])
    .await;
    let err_tc = fetch_all_pages(
        &make_loopback_client(&base_tc),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect_err("totalCount mismatch must fail");
    assert!(matches!(err_tc, EgroupError::PaginationAnomaly { .. }));

    // 3. Cross-page duplicate items -> PaginationAnomaly
    let (base_dup, _) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/page_2_duplicate_items.xml")),
    ])
    .await;
    let err_dup = fetch_all_pages(
        &make_loopback_client(&base_dup),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect_err("cross-page duplicate must fail");
    assert!(matches!(err_dup, EgroupError::PaginationAnomaly { .. }));

    // 4. Truncated zero-item page before totalCount -> PaginationAnomaly
    let (base_trunc, _) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/page_2_truncated_zero_items.xml")),
    ])
    .await;
    let err_trunc = fetch_all_pages(
        &make_loopback_client(&base_trunc),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect_err("truncated zero-item page must fail");
    assert!(matches!(err_trunc, EgroupError::PaginationAnomaly { .. }));
}

#[tokio::test]
async fn group7_budget_limits_and_rate_limiting() {
    let key = SecretString::new("SYNTHETIC_DUMMY_KEY_DO_NOT_USE").unwrap();
    let query = QueryParams {
        num_of_rows: 2,
        presentn_year: Some("202505".to_string()),
        ..QueryParams::default()
    };

    // 1. max_pages == 0 -> 0 HTTP requests
    let (base_zero, rec_zero) = spawn_mock_server(vec![MockReply::xml_200(read_fixture(
        "ftc/edge/page_1_of_2.xml",
    ))])
    .await;
    let err_zero_pages = fetch_all_pages(
        &make_loopback_client(&base_zero),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions {
            budget: FetchBudget {
                max_pages: 0,
                max_requests: 5,
                max_bytes: 1024 * 1024,
                rate_limit_per_sec: None,
            },
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect_err("max_pages=0 must fail");
    assert!(matches!(err_zero_pages, EgroupError::BudgetExceeded { .. }));
    assert_eq!(rec_zero.lock().unwrap().len(), 0);

    // 2. max_requests == 0 -> 0 HTTP requests
    let err_zero_reqs = fetch_all_pages(
        &make_loopback_client(&base_zero),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions {
            budget: FetchBudget {
                max_pages: 5,
                max_requests: 0,
                max_bytes: 1024 * 1024,
                rate_limit_per_sec: None,
            },
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect_err("max_requests=0 must fail");
    assert!(matches!(err_zero_reqs, EgroupError::BudgetExceeded { .. }));
    assert_eq!(rec_zero.lock().unwrap().len(), 0);

    // 3. max_pages = 1 on 2-page dataset -> stops after 1 HTTP request
    let (base_1p, rec_1p) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/page_2_of_2.xml")),
    ])
    .await;
    let err_1p = fetch_all_pages(
        &make_loopback_client(&base_1p),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions {
            budget: FetchBudget {
                max_pages: 1,
                max_requests: 10,
                max_bytes: 1024 * 1024,
                rate_limit_per_sec: None,
            },
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect_err("max_pages=1 must stop before page 2");
    assert!(matches!(err_1p, EgroupError::BudgetExceeded { .. }));
    assert_eq!(rec_1p.lock().unwrap().len(), 1);

    // 4. max_bytes exceeded
    let (base_bytes, _) = spawn_mock_server(vec![MockReply::xml_200(read_fixture(
        "ftc/edge/page_1_of_2.xml",
    ))])
    .await;
    let err_bytes = fetch_all_pages(
        &make_loopback_client(&base_bytes),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions {
            budget: FetchBudget {
                max_pages: 5,
                max_requests: 5,
                max_bytes: 100,
                rate_limit_per_sec: None,
            },
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect_err("max_bytes=100 must fail");
    assert!(matches!(err_bytes, EgroupError::BudgetExceeded { .. }));

    // 5. Rate limiting across 2 pages (5 req/s => >= 180ms gap)
    let (base_rl, _) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/edge/page_1_of_2.xml")),
        MockReply::xml_200(read_fixture("ftc/edge/page_2_of_2.xml")),
    ])
    .await;
    let start = Instant::now();
    let res_rl = fetch_all_pages(
        &make_loopback_client(&base_rl),
        OperationId::AffiliationCompSttusList.spec(),
        &query,
        &key,
        &FetchOptions {
            budget: FetchBudget {
                max_pages: 5,
                max_requests: 5,
                max_bytes: 1024 * 1024,
                rate_limit_per_sec: NonZeroU32::new(5),
            },
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect("rate-limited 2-page fetch succeeds");
    assert_eq!(res_rl.items.len(), 3);
    assert!(
        start.elapsed().as_millis() >= 150,
        "expected rate limit delay >=150ms, got {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn group8_freshness_and_15091902_post_202305_cutoff_warning() {
    let key = SecretString::new("SYNTHETIC_DUMMY_KEY_DO_NOT_USE").unwrap();

    // 1. publicYmListApi freshness check
    let (base_ym, _) = spawn_mock_server(vec![MockReply::xml_200(read_fixture(
        "ftc/flat/01_publicYmList.xml",
    ))])
    .await;
    let (_, entries) = fetch_public_ym(
        &make_loopback_client(&base_ym),
        &key,
        None,
        None,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect("publicYm fetch succeeds");
    assert_eq!(entries.len(), 2);

    let check_designated =
        check_ym_freshness(OperationId::AppnGroupSttusList.spec(), "202505", &entries);
    assert!(check_designated.is_available);
    assert_eq!(
        check_designated.latest_available_ym.as_deref(),
        Some("202505")
    );
    assert!(check_designated.warning.is_none());

    let check_holding = check_ym_freshness(
        OperationId::HoldingProgCompStusList.spec(),
        "202505",
        &entries,
    );
    assert!(!check_holding.is_available);
    assert_eq!(check_holding.latest_available_ym.as_deref(), Some("202412"));
    assert!(check_holding.warning.is_some());

    // 2. 15091902 post-202305 cutoff returns Ok empty with warning in both result & provenance
    let (base_cutoff, _) = spawn_mock_server(vec![MockReply::xml_200(read_fixture(
        "ftc/errors/15091902_post_202305_empty.xml",
    ))])
    .await;
    let cutoff_res = fetch_all_pages(
        &make_loopback_client(&base_cutoff),
        OperationId::TypeOfBusinessCompSttusList.spec(),
        &QueryParams {
            presentn_year: Some("202405".to_string()),
            ..QueryParams::default()
        },
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect("post-202305 empty response succeeds with warning");
    assert!(cutoff_res.items.is_empty());
    assert!(
        cutoff_res
            .warnings
            .iter()
            .any(|w| w.contains("202305") && w.contains("202405"))
    );
    assert_eq!(cutoff_res.warnings, cutoff_res.provenance.warnings);
}

#[tokio::test]
async fn group9_opt_in_cache_isolation_manifest_redaction_and_integrity() {
    let temp = TempDir::new().expect("temp dir");
    let ws = temp.path();

    // 1. Default off when CLI & env unset
    assert_eq!(
        resolve_cache_dir_with(None, ws, |_| None).expect("default none"),
        None
    );

    // 2. Traversal & external absolute paths rejected pre-flight with 0 writes
    assert!(matches!(
        resolve_cache_dir_with(Some(Path::new("../outside")), ws, |_| None),
        Err(EgroupError::PathViolation { .. })
    ));
    let invalid_cfg = CacheConfig {
        disk_cache_dir: Some(PathBuf::from("../outside")),
        workspace_root: Some(ws.to_path_buf()),
        ..CacheConfig::default()
    };
    assert!(matches!(
        CacheStore::new(invalid_cfg),
        Err(EgroupError::PathViolation { .. })
    ));

    // 3. Opt-in disk cache inside workspace
    let cache_dir = resolve_cache_dir_with(None, ws, |k| {
        if k == "EGROUP_CACHE_DIR" {
            Some("cache_run".to_string())
        } else {
            None
        }
    })
    .expect("resolve valid cache dir")
    .expect("cache dir present");

    let store = CacheStore::new(CacheConfig {
        disk_cache_dir: Some(cache_dir.clone()),
        workspace_root: Some(ws.to_path_buf()),
        ..CacheConfig::default()
    })
    .expect("create CacheStore");

    let creds = read_dummy_credentials();
    let special_key_str = creds["ftc_special_chars_key"].as_str().unwrap();
    let key = SecretString::new(special_key_str).unwrap();

    let raw_xml = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
    let (base_url, recorded) = spawn_mock_server(vec![
        MockReply::xml_200(raw_xml.clone()),
        MockReply {
            status: 403,
            content_type: "application/xml".to_string(),
            body: read_fixture("ftc/errors/http_403_unregistered_key_30.xml"),
        },
    ])
    .await;
    let client = make_loopback_client(&base_url);
    let query = QueryParams {
        presentn_year: Some("202505".to_string()),
        ..QueryParams::default()
    };

    // First fetch -> network (1 request), writes raw/ derived/ manifest.jsonl
    let res1 = fetch_all_pages(
        &client,
        OperationId::AppnGroupSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        Some(&store),
    )
    .await
    .expect("first fetch succeeds");
    assert!(!res1.provenance.cache_hit);
    assert_eq!(recorded.lock().unwrap().len(), 1);

    // Second fetch -> moka memory hit (0 additional HTTP requests)
    let res2 = fetch_all_pages(
        &client,
        OperationId::AppnGroupSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        Some(&store),
    )
    .await
    .expect("second fetch hits moka");
    assert!(res2.provenance.cache_hit);
    assert_eq!(res2.items, res1.items);
    assert_eq!(recorded.lock().unwrap().len(), 1);

    // Fresh CacheStore (empty moka) -> hits disk cache and verifies SHA256 (0 additional HTTP requests)
    let fresh_store = CacheStore::new(CacheConfig {
        disk_cache_dir: Some(cache_dir.clone()),
        workspace_root: Some(ws.to_path_buf()),
        ..CacheConfig::default()
    })
    .expect("reopen CacheStore");
    let res3 = fetch_all_pages(
        &client,
        OperationId::AppnGroupSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        Some(&fresh_store),
    )
    .await
    .expect("third fetch hits disk cache");
    assert!(res3.provenance.cache_hit);
    assert_eq!(res3.items, res1.items);
    assert_eq!(recorded.lock().unwrap().len(), 1);

    // Inspect raw/, derived/, manifest.jsonl
    let manifest_text = std::fs::read_to_string(cache_dir.join("manifest.jsonl")).unwrap();
    let lines: Vec<&str> = manifest_text.lines().collect();
    assert_eq!(lines.len(), 1);
    let entry: ManifestEntry = serde_json::from_str(lines[0]).expect("valid ManifestEntry JSON");
    assert_eq!(entry.sha256, sha256_hex(&raw_xml));
    assert!(entry.raw_rel_path.starts_with("raw/"));
    assert!(entry.derived_rel_path.starts_with("derived/"));
    assert!(cache_dir.join(&entry.raw_rel_path).exists());
    assert!(cache_dir.join(&entry.derived_rel_path).exists());
    assert!(!manifest_text.contains(special_key_str));
    assert!(!manifest_text.contains("SYNTHETIC%2BKEY"));
    assert!(entry.redacted_url.contains("[REDACTED]"));

    // Tamper raw file -> fresh CacheStore detects SHA256 mismatch
    std::fs::write(cache_dir.join(&entry.raw_rel_path), b"corrupted").unwrap();
    let tampered_store = CacheStore::new(CacheConfig {
        disk_cache_dir: Some(cache_dir.clone()),
        workspace_root: Some(ws.to_path_buf()),
        ..CacheConfig::default()
    })
    .expect("reopen CacheStore");
    let err_tamper = fetch_all_pages(
        &client,
        OperationId::AppnGroupSttusList.spec(),
        &query,
        &key,
        &FetchOptions::default(),
        Some(&tampered_store),
    )
    .await
    .expect_err("tampered raw cache must fail SHA256 check");
    assert!(matches!(err_tamper, EgroupError::InvalidInput { .. }));

    // Error response (HTTP 403) is NOT cached
    let err_query = QueryParams {
        presentn_year: Some("202405".to_string()),
        ..QueryParams::default()
    };
    let err_403 = fetch_all_pages(
        &client,
        OperationId::AppnGroupSttusList.spec(),
        &err_query,
        &key,
        &FetchOptions::default(),
        Some(&store),
    )
    .await
    .expect_err("403 must fail");
    assert!(matches!(
        err_403,
        EgroupError::HttpAuthDenied { status: 403, .. }
    ));
    let manifest_after_403 = std::fs::read_to_string(cache_dir.join("manifest.jsonl")).unwrap();
    assert_eq!(manifest_after_403.lines().count(), 1);
}

#[tokio::test]
async fn group10_test_loopback_guards_key_non_double_encoding_and_redaction() {
    // 1. is_pre_percent_encoded edge cases
    assert!(is_pre_percent_encoded("SYNTHETIC%2BKEY%2FTEST%3D01"));
    assert!(is_pre_percent_encoded("SYNTHETIC%2bkey%3d01"));
    assert!(is_pre_percent_encoded(
        "SYNTHETIC%5FDUMMY%5FKEY%5FDO%5FNOT%5FUSE"
    ));
    assert!(!is_pre_percent_encoded("SYNTHETIC+KEY/TEST=01"));
    assert!(!is_pre_percent_encoded("KEY%2"));
    assert!(!is_pre_percent_encoded("100%"));
    assert!(!is_pre_percent_encoded("KEY%ZZ"));
    assert!(!is_pre_percent_encoded("KEY%2B+RAW"));
    assert!(!is_pre_percent_encoded("PLAIN_ASCII"));

    // 2. redact_secrets catches pre-encoded lowercase hex and decoded forms
    let pre_secret = SecretString::new("SYNTHETIC%2BKEY%2FTEST%3D01").unwrap();
    let leaky_log = "echoed raw=SYNTHETIC+KEY/TEST=01 lower=SYNTHETIC%2bKEY%2fTEST%3d01 orig=SYNTHETIC%2BKEY%2FTEST%3D01";
    let cleaned = redact_secrets(leaky_log, &[&pre_secret]);
    assert!(!cleaned.contains("SYNTHETIC+KEY"));
    assert!(!cleaned.contains("SYNTHETIC%2b"));
    assert!(!cleaned.contains("SYNTHETIC%2B"));
    assert_eq!(
        cleaned,
        "echoed raw=[REDACTED] lower=[REDACTED] orig=[REDACTED]"
    );

    // 3. Wire tests with raw special-char key & pre-percent-encoded key, plus ServiceKey vs serviceKey
    let creds = read_dummy_credentials();
    let raw_special = SecretString::new(creds["ftc_special_chars_key"].as_str().unwrap()).unwrap();
    let pre_encoded =
        SecretString::new(creds["ftc_special_percent_encoded"].as_str().unwrap()).unwrap();

    let (base_url, recorded) = spawn_mock_server(vec![
        MockReply::xml_200(read_fixture("ftc/flat/02_appnGroupSttusList.xml")),
        MockReply::xml_200(read_fixture("ftc/flat/16_holdingProgCompStusList.xml")),
    ])
    .await;
    let client = make_loopback_client(&base_url);

    // Op 2 uses ServiceKey (capital S) + raw special key -> encodes to %2B/%2F/%3D once
    let typed_params_op2: Vec<(&str, String)> = vec![
        ("pageNo", "1".to_string()),
        ("numOfRows", "10".to_string()),
        ("presentnYear", "202505".to_string()),
    ];
    client
        .fetch_operation(
            OperationId::AppnGroupSttusList.spec(),
            &typed_params_op2,
            &raw_special,
        )
        .await
        .expect("op2 request succeeds");

    // Op 16 uses serviceKey (lowercase s) + pre-encoded key -> NO double-encoding (%252B)
    let params_op16: Vec<(&str, String)> = vec![
        ("pageNo", "1".to_string()),
        ("numOfRows", "10".to_string()),
        ("presentnYm", "202412".to_string()),
    ];
    client
        .fetch_operation(
            OperationId::HoldingProgCompStusList.spec(),
            &params_op16,
            &pre_encoded,
        )
        .await
        .expect("op16 request succeeds");

    let reqs = recorded.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, "GET");
    assert!(
        reqs[0]
            .path
            .ends_with("/appnGroupSttusList/appnGroupSttusListApi")
    );
    assert!(
        reqs[0]
            .raw_query
            .contains("ServiceKey=SYNTHETIC%2BKEY%2FTEST%3D01")
    );
    assert!(!reqs[0].raw_query.contains("%252B"));

    assert!(
        reqs[1]
            .path
            .ends_with("/holdingProgCompSttusList/holdingProgCompStusListApi")
    );
    assert!(
        reqs[1]
            .raw_query
            .contains("serviceKey=SYNTHETIC%2BKEY%2FTEST%3D01")
    );
    assert!(!reqs[1].raw_query.contains("%252B"));
    assert!(!reqs[1].raw_query.contains("%252F"));
    assert!(!reqs[1].raw_query.contains("%253D"));

    // 4. redacted_operation_url never exposes key
    let redacted_url = client
        .redacted_operation_url(OperationId::AppnGroupSttusList.spec(), &typed_params_op2)
        .expect("redacted url");
    assert!(redacted_url.contains("ServiceKey=[REDACTED]"));
    assert!(!redacted_url.contains("SYNTHETIC"));

    // 5. test-loopback strict host/scheme guards
    #[cfg(feature = "test-loopback")]
    {
        let err_http_evil = EgroupHttpClient::from_env_or_default_with(
            TEST_FTC_BASE_URL_ENV,
            FTC_API_BASE_URL,
            FTC_ALLOWED_HOSTS,
            ClientConfig::default(),
            |_| Some("http://evil.example.invalid".to_string()),
        )
        .expect_err("non-loopback http must fail");
        assert!(matches!(err_http_evil, EgroupError::InsecureScheme));

        let err_https_evil = EgroupHttpClient::from_env_or_default_with(
            TEST_FTC_BASE_URL_ENV,
            FTC_API_BASE_URL,
            FTC_ALLOWED_HOSTS,
            ClientConfig::default(),
            |_| Some("https://evil.example.invalid".to_string()),
        )
        .expect_err("disallowed https host must fail");
        assert!(matches!(err_https_evil, EgroupError::DisallowedHost { .. }));

        for valid_loopback in [
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
            "http://localhost:8080",
        ] {
            assert!(
                EgroupHttpClient::from_env_or_default_with(
                    TEST_FTC_BASE_URL_ENV,
                    FTC_API_BASE_URL,
                    FTC_ALLOWED_HOSTS,
                    ClientConfig::default(),
                    |_| Some(valid_loopback.to_string()),
                )
                .is_ok(),
                "expected loopback {valid_loopback} to succeed"
            );
        }
    }
}

#[test]
fn regression_looks_like_html_utf8_byte_64_boundary_and_html_prefixes() {
    let limits = XmlParseLimits::default();
    let spec = OperationId::AppnGroupSttusList.spec();

    // 1. Compact Korean XML without <?xml ...?> where byte 64 falls inside a Hangul character
    let compact_xml = "<appnGroupSttusList><unityGrupNm>가나다라마바사아자차카</unityGrupNm><resultCode>00</resultCode></appnGroupSttusList>";
    assert!(!compact_xml.is_char_boundary(64));
    let parsed = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("application/xml; charset=UTF-8".to_string()),
            body: compact_xml.as_bytes().to_vec(),
        },
        spec,
        &limits,
    )
    .expect("compact Korean XML crossing byte 64 must not panic");
    assert_eq!(parsed.header.result_code, "00");

    // 2. HTTP 500 & HTTP 200 text/plain Korean error messages >= 66 bytes crossing byte 64
    let korean_plain = "오류 - 서버 내부 오류가 발생하였습니다. 잠시 후에 다시 시도하십시오.";
    assert!(korean_plain.len() >= 66);
    assert!(!korean_plain.is_char_boundary(64));

    let err_500 = parse_ftc_response(
        &HttpResponsePayload {
            status: 500,
            content_type: Some("text/plain; charset=UTF-8".to_string()),
            body: korean_plain.as_bytes().to_vec(),
        },
        spec,
        &limits,
    )
    .expect_err("HTTP 500 Korean plain text must return EgroupError without panicking");
    assert!(
        matches!(err_500, EgroupError::Network(_)),
        "got {err_500:?}"
    );

    let err_200_plain = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: Some("text/plain; charset=UTF-8".to_string()),
            body: korean_plain.as_bytes().to_vec(),
        },
        spec,
        &limits,
    )
    .expect_err("HTTP 200 Korean plain text must return XmlParse without panicking");
    assert!(
        matches!(err_200_plain, EgroupError::XmlParse(_)),
        "got {err_200_plain:?}"
    );

    // 3. Case-insensitive HTML prefix detection after BOM/whitespace remains intact
    for html_body in [
        "\u{feff}  <!DoCtYpE hTmL><html><body>err</body></html>",
        "   <HTML><head></head><body>err</body></HTML>",
    ] {
        let err_html = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: Some("application/xml".to_string()),
                body: html_body.as_bytes().to_vec(),
            },
            spec,
            &limits,
        )
        .expect_err("HTML disguised as XML must fail");
        assert!(matches!(err_html, EgroupError::XmlParse(_)));
    }
}

#[test]
fn regression_redact_secrets_mixed_case_percent_escapes_and_case_sensitive_text() {
    let pre_secret = SecretString::new("SYNTHETIC%2BKEY%2FTEST%3D01").unwrap();

    // Mixed-case %XX escapes outside serviceKey= query boundaries must redact
    let mixed_input = "echoed=SYNTHETIC%2bKEY%2FTEST%3d01";
    assert_eq!(
        redact_secrets(mixed_input, &[&pre_secret]),
        "echoed=[REDACTED]"
    );

    // Multibyte UTF-8 context around mixed-case %XX escapes must stay valid
    let utf8_mixed = "한글접두:SYNTHETIC%2BKEY%2fTEST%3d01:한글접미";
    assert_eq!(
        redact_secrets(utf8_mixed, &[&pre_secret]),
        "한글접두:[REDACTED]:한글접미"
    );

    // Non-percent ASCII case mismatches must NOT false-positively redact
    let lower_non_pct = "echoed=synthetic%2bkey%2ftest%3d01";
    assert_eq!(redact_secrets(lower_non_pct, &[&pre_secret]), lower_non_pct);

    let partial_lower_non_pct = "echoed=SYNTHETIC%2bkey%2FTEST%3d01";
    assert_eq!(
        redact_secrets(partial_lower_non_pct, &[&pre_secret]),
        partial_lower_non_pct
    );
}

#[tokio::test]
async fn regression_pagination_page_no_gt_1_and_freshness_job_se_code() {
    let key = SecretString::new("SYNTHETIC_DUMMY_KEY_DO_NOT_USE").unwrap();
    let spec = OperationId::AffiliationCompSttusList.spec();

    // 1. fetch_all_pages = false with query.page_no = 2 on empty trailing page -> Ok(empty)
    let empty_page_2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<affiliationCompSttusList>
  <resultCode>00</resultCode><resultMsg>SUCCESS</resultMsg>
  <numOfRows>2</numOfRows><pageNo>2</pageNo><totalCount>2</totalCount>
</affiliationCompSttusList>"#;
    let (base_trailing, rec_trailing) =
        spawn_mock_server(vec![MockReply::xml_200(empty_page_2.as_bytes().to_vec())]).await;
    let trailing_res = fetch_all_pages(
        &make_loopback_client(&base_trailing),
        spec,
        &QueryParams {
            page_no: 2,
            num_of_rows: 2,
            presentn_year: Some("202505".to_string()),
            ..QueryParams::default()
        },
        &key,
        &FetchOptions {
            fetch_all_pages: false,
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect("single-page fetch on empty trailing page 2 must succeed");
    assert!(trailing_res.items.is_empty());
    assert_eq!(trailing_res.pages_fetched, 1);
    assert_eq!(trailing_res.reported_total_count, Some(2));
    assert_eq!(rec_trailing.lock().unwrap().len(), 1);

    // 2. fetch_all_pages = false with query.page_no = 1 & totalCount > 0 & 0 items -> still anomalous
    let empty_page_1_nonzero_tc = r#"<?xml version="1.0" encoding="UTF-8"?>
<affiliationCompSttusList>
  <resultCode>00</resultCode><resultMsg>SUCCESS</resultMsg>
  <numOfRows>2</numOfRows><pageNo>1</pageNo><totalCount>2</totalCount>
</affiliationCompSttusList>"#;
    let (base_p1_anom, _) = spawn_mock_server(vec![MockReply::xml_200(
        empty_page_1_nonzero_tc.as_bytes().to_vec(),
    )])
    .await;
    let err_p1 = fetch_all_pages(
        &make_loopback_client(&base_p1_anom),
        spec,
        &QueryParams {
            page_no: 1,
            num_of_rows: 2,
            presentn_year: Some("202505".to_string()),
            ..QueryParams::default()
        },
        &key,
        &FetchOptions {
            fetch_all_pages: false,
            ..FetchOptions::default()
        },
        None,
    )
    .await
    .expect_err("page 1 returning 0 items when totalCount=2 must remain PaginationAnomaly");
    assert!(matches!(err_p1, EgroupError::PaginationAnomaly { .. }));

    // 3. fetch_all_pages = true with query.page_no = 2 resuming on page 2 of 2 (totalCount=3, numOfRows=2)
    let (base_resume, rec_resume) = spawn_mock_server(vec![MockReply::xml_200(read_fixture(
        "ftc/edge/page_2_of_2.xml",
    ))])
    .await;
    let resume_res = fetch_all_pages(
        &make_loopback_client(&base_resume),
        spec,
        &QueryParams {
            page_no: 2,
            num_of_rows: 2,
            presentn_year: Some("202505".to_string()),
            ..QueryParams::default()
        },
        &key,
        &FetchOptions::default(),
        None,
    )
    .await
    .expect("resuming fetch_all_pages at page 2 of 2 must succeed without requesting page 3");
    assert_eq!(resume_res.pages_fetched, 1);
    assert_eq!(resume_res.items.len(), 1);
    assert_eq!(resume_res.reported_total_count, Some(3));
    assert_eq!(rec_resume.lock().unwrap().len(), 1);

    // 4. check_ym_freshness must NOT fall back across jobSeCode (0001 vs 0003)
    let only_0001 = vec![PublicYmEntry {
        job_se_code: "0001".to_string(),
        othbc_ym: "202505".to_string(),
    }];
    let holding_check = check_ym_freshness(
        OperationId::HoldingProgCompStusList.spec(),
        "202505",
        &only_0001,
    );
    assert!(!holding_check.is_available);
    assert!(holding_check.available_yms.is_empty());
    assert_eq!(holding_check.latest_available_ym, None);
    assert!(holding_check.warning.is_some());

    let only_0003 = vec![PublicYmEntry {
        job_se_code: "0003".to_string(),
        othbc_ym: "202412".to_string(),
    }];
    let designated_check =
        check_ym_freshness(OperationId::AppnGroupSttusList.spec(), "202412", &only_0003);
    assert!(!designated_check.is_available);
    assert!(designated_check.available_yms.is_empty());
    assert_eq!(designated_check.latest_available_ym, None);
    assert!(designated_check.warning.is_some());
}
