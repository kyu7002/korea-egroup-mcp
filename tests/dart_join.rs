use korea_egroup_mcp::registry::OperationId;
use korea_egroup_mcp::{
    ClientConfig, CorpCodeEntry, DartCompanyRecord, EgroupError, EgroupHttpClient,
    HttpResponsePayload, JoinStatus, OPENDART_API_KEY_ENV_VARS, OpenDartClient, SecretString,
    XmlParseLimits, ZipLimits, all_operations, join_ftc_with_dart, load_dart_companies_from_path,
    normalize_bizr_no, normalize_corp_name, normalize_jurir_no, parse_corp_code_xml,
    parse_corp_code_xml_with_secrets, parse_corp_code_zip_bytes, parse_dart_companies_json,
    parse_ftc_response,
};
#[cfg(feature = "test-loopback")]
use korea_egroup_mcp::{OPENDART_ALLOWED_HOSTS, OPENDART_API_BASE_URL, TEST_OPENDART_BASE_URL_ENV};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
#[cfg(not(feature = "test-loopback"))]
use url::Url;
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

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

fn parse_ftc_fixture(op: OperationId, rel: &str) -> Vec<BTreeMap<String, String>> {
    let spec = all_operations()
        .iter()
        .find(|s| s.id == op)
        .expect("operation spec exists");
    let payload = HttpResponsePayload {
        status: 200,
        content_type: Some("application/xml; charset=UTF-8".to_string()),
        body: read_fixture(rel),
    };
    parse_ftc_response(&payload, spec, &XmlParseLimits::default())
        .expect("valid FTC fixture XML")
        .items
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
    fn json_200(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: "application/json; charset=UTF-8".to_string(),
            body,
        }
    }

    fn zip_200(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            content_type: "application/zip".to_string(),
            body,
        }
    }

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

fn make_opendart_loopback_client(base_url: &str, api_key: &str) -> OpenDartClient {
    let http = {
        #[cfg(feature = "test-loopback")]
        {
            EgroupHttpClient::from_env_or_default_with(
                TEST_OPENDART_BASE_URL_ENV,
                OPENDART_API_BASE_URL,
                OPENDART_ALLOWED_HOSTS,
                ClientConfig::default(),
                |name| {
                    if name == TEST_OPENDART_BASE_URL_ENV {
                        Some(base_url.to_string())
                    } else {
                        None
                    }
                },
            )
            .expect("opendart loopback client")
        }
        #[cfg(not(feature = "test-loopback"))]
        {
            let parsed = Url::parse(base_url).expect("valid loopback url");
            EgroupHttpClient::new_loopback_for_tests(parsed, ClientConfig::default())
                .expect("opendart loopback client")
        }
    };

    OpenDartClient::with_client_and_key(http, SecretString::new(api_key).expect("valid key"))
}

fn assert_no_secret_leaked(text: &str, secret: &str) {
    assert!(
        !text.contains(secret),
        "raw secret leaked into output/error: {text}"
    );
    let encoded_plus = secret
        .replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D");
    assert!(
        !text.contains(&encoded_plus),
        "percent-encoded secret leaked into output/error: {text}"
    );
}

#[test]
fn t1_normalization_rules_and_leading_zeros() {
    // Valid jurir_no with hyphens, ASCII whitespace, Unicode whitespace, and leading zeros
    assert_eq!(
        normalize_jurir_no("0012345678901").unwrap(),
        "0012345678901"
    );
    assert_eq!(
        normalize_jurir_no("001234-5678901").unwrap(),
        "0012345678901"
    );
    assert_eq!(
        normalize_jurir_no(" 001234\u{00A0}-\u{3000}5678901\t\n").unwrap(),
        "0012345678901"
    );
    assert_eq!(
        normalize_jurir_no("990000-0000005").unwrap(),
        "9900000000005"
    );

    // Invalid jurir_no cases
    for bad in [
        "",
        "   ",
        "123456789012",               // 12 digits
        "12345678901234",             // 14 digits
        "００１２３４５６７８９０１", // full-width digits
        "001234567890A",              // non-digit ASCII
    ] {
        assert!(
            matches!(
                normalize_jurir_no(bad),
                Err(EgroupError::InvalidInput { ref field, .. }) if field == "jurir_no"
            ),
            "expected InvalidInput for '{bad}'"
        );
    }

    // Valid & invalid bizr_no (comparison-only helper)
    assert_eq!(normalize_bizr_no("001-23-45678").unwrap(), "0012345678");
    assert_eq!(
        normalize_bizr_no("001\u{3000}23-45678").unwrap(),
        "0012345678"
    );
    assert!(normalize_bizr_no("123456789").is_err());
    assert!(normalize_bizr_no("12345678901").is_err());
    assert!(normalize_bizr_no("００１２３４５６７８").is_err());

    // Comparison-only corporate name normalization
    assert_eq!(normalize_corp_name("(주)합성알파"), "합성알파");
    assert_eq!(normalize_corp_name("주식회사 합성 알파"), "합성알파");
    assert_eq!(normalize_corp_name("합성알파 ㈜"), "합성알파");
    assert_eq!(normalize_corp_name("Synthetic Alpha"), "syntheticalpha");
    assert_eq!(normalize_corp_name("(주)"), "");

    // Fixture preservation checks
    let exact: Vec<DartCompanyRecord> =
        parse_dart_companies_json(&read_fixture("dart/company_exact_00000001.json")).unwrap();
    assert_eq!(exact.len(), 1);
    assert_eq!(exact[0].corp_code, "00000001");
    assert_eq!(exact[0].stock_code.as_deref(), Some("000101"));
    assert_eq!(exact[0].jurir_no.as_deref(), Some("0012345678901"));
    assert_eq!(exact[0].bizr_no.as_deref(), Some("0012345678"));

    let unlisted: Vec<DartCompanyRecord> =
        parse_dart_companies_json(&read_fixture("dart/company_hyphen_unlisted_00000006.json"))
            .unwrap();
    assert_eq!(unlisted[0].stock_code.as_deref(), Some(""));
    assert_eq!(
        normalize_jurir_no(unlisted[0].jurir_no.as_deref().unwrap()).unwrap(),
        "9900000000005"
    );
}

#[test]
fn t2_bundle_loading_and_path_traversal_guard() {
    let temp = TempDir::new().expect("temp dir");
    let root = temp.path();

    // Stage single, array, and {"companies": [...]} bundles inside root
    let inputs_dir = root.join("inputs");
    std::fs::create_dir_all(&inputs_dir).expect("mkdir inputs");

    std::fs::write(
        inputs_dir.join("single.json"),
        read_fixture("dart/company_exact_00000001.json"),
    )
    .unwrap();
    std::fs::write(
        inputs_dir.join("bundle.json"),
        read_fixture("dart/companies_bundle.json"),
    )
    .unwrap();

    let bundle_bytes = read_fixture("dart/companies_bundle.json");
    let bundle_val: serde_json::Value = serde_json::from_slice(&bundle_bytes).unwrap();
    let wrapped = serde_json::json!({ "companies": bundle_val });
    std::fs::write(
        inputs_dir.join("wrapped_companies.json"),
        serde_json::to_vec_pretty(&wrapped).unwrap(),
    )
    .unwrap();

    std::fs::write(
        inputs_dir.join("err_013.json"),
        read_fixture("dart/opendart_error_013_nodata.json"),
    )
    .unwrap();
    std::fs::write(
        inputs_dir.join("err_100.json"),
        read_fixture("dart/opendart_error_100_invalid_field.json"),
    )
    .unwrap();

    let loaded_single =
        load_dart_companies_from_path(root, Path::new("inputs/single.json")).unwrap();
    assert_eq!(loaded_single.len(), 1);
    assert_eq!(loaded_single[0].corp_code, "00000001");

    let loaded_array =
        load_dart_companies_from_path(root, Path::new("inputs/bundle.json")).unwrap();
    assert_eq!(loaded_array.len(), 6);

    let loaded_wrapped =
        load_dart_companies_from_path(root, Path::new("inputs/wrapped_companies.json")).unwrap();
    assert_eq!(loaded_wrapped, loaded_array);

    // Error JSONs must be rejected cleanly with status preserved
    let err_013 =
        load_dart_companies_from_path(root, Path::new("inputs/err_013.json")).unwrap_err();
    assert!(matches!(
        err_013,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "013"
    ));

    let err_100 =
        load_dart_companies_from_path(root, Path::new("inputs/err_100.json")).unwrap_err();
    assert!(matches!(
        err_100,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "100"
    ));

    // Path traversal / external path targets from fixture must all fail with PathViolation
    let targets: serde_json::Value =
        serde_json::from_slice(&read_fixture("security/path_traversal_targets.json")).unwrap();
    for raw_target in targets["disallowed_paths"].as_array().unwrap() {
        let target_str = raw_target.as_str().unwrap();
        let res = load_dart_companies_from_path(root, Path::new(target_str));
        assert!(
            matches!(res, Err(EgroupError::PathViolation { .. })),
            "expected PathViolation for '{target_str}', got {res:?}"
        );
    }
}

#[test]
fn t3_offline_join_all_four_statuses_and_no_name_auto_join() {
    let ftc_items = parse_ftc_fixture(
        OperationId::AffiliationCompSttusList,
        "ftc/flat/05_affiliationCompSttusList.xml",
    );
    assert_eq!(ftc_items.len(), 5);

    let dart_bundle =
        parse_dart_companies_json(&read_fixture("dart/companies_bundle.json")).unwrap();
    let report = join_ftc_with_dart(&ftc_items, &dart_bundle);

    assert_eq!(report.total_ftc_records, 5);
    assert_eq!(report.matched_exact_count, 2);
    assert_eq!(report.matched_renamed_count, 1);
    assert_eq!(report.ambiguous_duplicate_count, 1);
    assert_eq!(report.unmatched_count, 1);
    assert_eq!(report.invalid_dart_jurir_count, 0);

    // Row 0: exact match with leading zero preserved
    assert_eq!(report.rows[0].status, JoinStatus::MatchedExact);
    assert_eq!(
        report.rows[0].normalized_jurirno.as_deref(),
        Some("0012345678901")
    );
    assert_eq!(report.rows[0].matched_dart_records.len(), 1);
    assert_eq!(report.rows[0].matched_dart_records[0].corp_code, "00000001");

    // Row 1: renamed (상호변경)
    assert_eq!(report.rows[1].status, JoinStatus::MatchedRenamed);
    assert!(report.rows[1].note.contains("상호변경"));
    assert_eq!(report.rows[1].matched_dart_records[0].corp_code, "00000002");

    // Row 2: ambiguous duplicate (00000003 & 00000004 share 9900000000003)
    assert_eq!(report.rows[2].status, JoinStatus::AmbiguousDuplicate);
    assert_eq!(report.rows[2].matched_dart_records.len(), 2);
    let dup_codes: Vec<&str> = report.rows[2]
        .matched_dart_records
        .iter()
        .map(|r| r.corp_code.as_str())
        .collect();
    assert_eq!(dup_codes, vec!["00000003", "00000004"]);
    assert_eq!(
        report.rows[2].matched_dart_records[1].stock_code.as_deref(),
        Some("")
    );

    // Row 3: same-name trap MUST remain Unmatched (NO auto-join on corporate name!)
    assert_eq!(report.rows[3].status, JoinStatus::Unmatched);
    assert!(report.rows[3].matched_dart_records.is_empty());
    assert_eq!(report.rows[3].ftc_name.as_deref(), Some("(주)동명이인함정"));
    assert!(
        report.rows[3]
            .note
            .contains("auto-join by corporate name disabled")
    );
    assert!(report.rows[3].note.contains("00000005"));

    // Row 4: hyphenated DART jurir_no normalized to 9900000000005, empty stock_code preserved
    assert_eq!(report.rows[4].status, JoinStatus::MatchedExact);
    assert_eq!(report.rows[4].matched_dart_records[0].corp_code, "00000006");
    assert_eq!(
        report.rows[4].matched_dart_records[0].stock_code.as_deref(),
        Some("")
    );
}

#[test]
fn t4_invalid_and_missing_jurir_cases_and_omitted_fields() {
    let invalid_dart =
        parse_dart_companies_json(&read_fixture("dart/company_invalid_jurir_cases.json")).unwrap();
    assert_eq!(invalid_dart.len(), 2);

    let ftc_omitted = parse_ftc_fixture(
        OperationId::AffiliationCompSttusList,
        "ftc/edge/conditional_omitted_fields_affiliation.xml",
    );
    let report = join_ftc_with_dart(&ftc_omitted, &invalid_dart);

    assert_eq!(report.invalid_dart_jurir_count, 2);
    assert_eq!(report.warnings.len(), 2);
    assert_eq!(report.unmatched_count, 1);
    assert_eq!(report.rows[0].status, JoinStatus::Unmatched);
    assert!(report.rows[0].normalized_jurirno.is_none());

    // Even if FTC has a matching corporate name but missing/invalid jurirno, must stay Unmatched
    let mut ftc_missing_jurir = BTreeMap::new();
    ftc_missing_jurir.insert("entrprsNm".to_string(), "(주)누락법인번호".to_string());
    ftc_missing_jurir.insert("jurirno".to_string(), "12345".to_string());
    let report_bad = join_ftc_with_dart(&[ftc_missing_jurir], &invalid_dart);
    assert_eq!(report_bad.unmatched_count, 1);
    assert_eq!(report_bad.rows[0].status, JoinStatus::Unmatched);
    assert!(report_bad.rows[0].matched_dart_records.is_empty());

    // When FTC omits entrprsNm on a valid jurirno match, should NOT falsely emit MatchedRenamed
    let exact_dart =
        parse_dart_companies_json(&read_fixture("dart/company_exact_00000001.json")).unwrap();
    let mut ftc_no_name = BTreeMap::new();
    ftc_no_name.insert("jurirno".to_string(), "0012345678901".to_string());
    let report_no_name = join_ftc_with_dart(&[ftc_no_name], &exact_dart);
    assert_eq!(report_no_name.matched_exact_count, 1);
    assert_eq!(report_no_name.matched_renamed_count, 0);
    assert_eq!(report_no_name.rows[0].status, JoinStatus::MatchedExact);
}

#[test]
fn t5_holding_company_precedence_cdpny_jurirno_and_op15() {
    let holding_dart =
        parse_dart_companies_json(&read_fixture("dart/companies_holding_bundle.json")).unwrap();

    // Op 15: holdingGenFinCompSttusListApi has unityGrupNm="가상샘플그룹" and NO entrprsNm
    let op15_items = parse_ftc_fixture(
        OperationId::HoldingGenFinCompSttusList,
        "ftc/flat/15_holdingGenFinCompSttusList.xml",
    );
    let op15_report = join_ftc_with_dart(&op15_items, &holding_dart);
    assert_eq!(op15_report.total_ftc_records, 2);
    // Row 0 (9900000000010 -> 00000010 (주)가상홀딩스) MUST be MatchedExact, NOT MatchedRenamed
    assert_eq!(op15_report.rows[0].status, JoinStatus::MatchedExact);
    assert!(op15_report.rows[0].ftc_name.is_none());
    assert_eq!(
        op15_report.rows[0].unity_grup_nm.as_deref(),
        Some("가상샘플그룹")
    );
    assert_eq!(
        op15_report.rows[0].matched_dart_records[0].corp_code,
        "00000010"
    );
    // Row 1 (0012345678901) is absent from companies_holding_bundle -> Unmatched
    assert_eq!(op15_report.rows[1].status, JoinStatus::Unmatched);

    // Op 16: holdingProgCompStusListApi has both holding jurirno (9900000000010) and cdpnyJurirno (9900000000011/12)
    let op16_items = parse_ftc_fixture(
        OperationId::HoldingProgCompStusList,
        "ftc/flat/16_holdingProgCompStusList.xml",
    );
    let op16_report = join_ftc_with_dart(&op16_items, &holding_dart);
    assert_eq!(op16_report.matched_exact_count, 2);
    assert_eq!(
        op16_report.rows[0].ftc_jurirno_field.as_deref(),
        Some("cdpnyJurirno")
    );
    assert_eq!(
        op16_report.rows[0].normalized_jurirno.as_deref(),
        Some("9900000000011")
    );
    assert_eq!(
        op16_report.rows[0].matched_dart_records[0].corp_code,
        "00000011"
    );
    assert_eq!(
        op16_report.rows[1].normalized_jurirno.as_deref(),
        Some("9900000000012")
    );
    assert_eq!(
        op16_report.rows[1].matched_dart_records[0].corp_code,
        "00000012"
    );

    // Op 16 with omitted fields & only parentJurirno fallback trap check
    let op16_omitted = parse_ftc_fixture(
        OperationId::HoldingProgCompStusList,
        "ftc/edge/conditional_omitted_fields_holding_prog.xml",
    );
    let op16_omitted_report = join_ftc_with_dart(&op16_omitted, &holding_dart);
    assert_eq!(op16_omitted_report.matched_exact_count, 1);
    assert_eq!(
        op16_omitted_report.rows[0].matched_dart_records[0].corp_code,
        "00000011"
    );

    // Ensure parentJurirno is NEVER used as a fallback join key
    let mut parent_only = BTreeMap::new();
    parent_only.insert("parentJurirno".to_string(), "9900000000010".to_string());
    parent_only.insert("cdpnyNm".to_string(), "(주)가상홀딩스".to_string());
    let parent_report = join_ftc_with_dart(&[parent_only], &holding_dart);
    assert_eq!(parent_report.unmatched_count, 1);
    assert_eq!(parent_report.rows[0].status, JoinStatus::Unmatched);
}

#[test]
fn t6_corp_code_xml_zero_jurir_no_assumption() {
    let zip_bytes = read_fixture("dart/corp_code_valid.zip");
    let entries: Vec<CorpCodeEntry> =
        parse_corp_code_zip_bytes(&zip_bytes, ZipLimits::default()).expect("valid corpCode ZIP");
    assert_eq!(entries.len(), 9);
    assert_eq!(entries[0].corp_code, "00000001");
    assert_eq!(entries[0].corp_name, "(주)합성알파");
    assert_eq!(
        entries[0].corp_eng_name.as_deref(),
        Some("Synthetic Alpha Co., Ltd.")
    );
    assert_eq!(entries[0].stock_code.as_deref(), Some("000101"));
    assert_eq!(entries[0].modify_date.as_deref(), Some("20250101"));

    // Unlisted entries with <stock_code> </stock_code> normalize whitespace-only stock_code to None
    let unlisted = entries
        .iter()
        .find(|e| e.corp_code == "00000006")
        .expect("00000006 present");
    assert_eq!(unlisted.stock_code, None);

    // Verify CorpCodeEntry serializes without jurir_no (never assumed or synthesized)
    let json = serde_json::to_string(&entries[0]).unwrap();
    assert!(!json.contains("jurir_no"));

    // Error XML status 100 parsed directly and via ZIP bytes entrypoint
    let err_xml = read_fixture("dart/corp_code_error_status_100.xml");
    let xml_err = parse_corp_code_xml(&err_xml).unwrap_err();
    assert!(matches!(
        xml_err,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "100"
    ));

    let zip_err = parse_corp_code_zip_bytes(&err_xml, ZipLimits::default()).unwrap_err();
    assert!(matches!(
        zip_err,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "100"
    ));

    // Direct XML parse ignoring hypothetical jurir_no tag without synthesizing it
    let synthetic_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<result>
  <list>
    <corp_code>00000077</corp_code>
    <corp_name>(주)테스트엔티티 &amp; Co</corp_name>
    <corp_eng_name>Test &amp; Co</corp_eng_name>
    <stock_code> </stock_code>
    <modify_date>20250101</modify_date>
    <jurir_no>9999999999999</jurir_no>
  </list>
</result>"#
        .as_bytes();
    let parsed = parse_corp_code_xml(synthetic_xml).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].corp_name, "(주)테스트엔티티 & Co");
    assert_eq!(parsed[0].stock_code, None);
}

fn build_zip_with_single_entry(name: &str, content: &[u8], method: CompressionMethod) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut writer = ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = SimpleFileOptions::default().compression_method(method);
        writer.start_file(name, options).expect("start_file");
        writer.write_all(content).expect("write_all");
        writer.finish().expect("finish zip");
    }
    buf
}

fn replace_bytes_all(haystack: &mut [u8], needle: &[u8], replacement: &[u8]) {
    assert_eq!(needle.len(), replacement.len());
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
        if &haystack[i..i + needle.len()] == needle {
            haystack[i..i + needle.len()].copy_from_slice(replacement);
            i += needle.len();
        } else {
            i += 1;
        }
    }
}

#[tokio::test]
async fn t7_opendart_loopback_company_and_corp_code_security() {
    let creds = read_dummy_credentials();
    let dart_key = creds["opendart_primary_key"].as_str().unwrap();
    let special_key = creds["ftc_special_chars_key"].as_str().unwrap();

    // 1. Missing API key returns MissingApiKey with 0 HTTP requests
    let missing_res = OpenDartClient::from_env_with_key_lookup(ClientConfig::default(), |_| None);
    assert!(matches!(
        missing_res,
        Err(EgroupError::MissingApiKey { env_vars }) if env_vars == OPENDART_API_KEY_ENV_VARS
    ));

    // 2. DART_API_KEY priority over OPENDART_API_KEY and fallback behavior
    let prio = OpenDartClient::from_env_with_key_lookup(ClientConfig::default(), |k| match k {
        "DART_API_KEY" => Some("PRIMARY_TEST_KEY".to_string()),
        "OPENDART_API_KEY" => Some("FALLBACK_TEST_KEY".to_string()),
        _ => None,
    })
    .unwrap();
    assert!(!format!("{prio:?}").contains("PRIMARY_TEST_KEY"));

    let fallback = OpenDartClient::from_env_with_key_lookup(ClientConfig::default(), |k| match k {
        "OPENDART_API_KEY" => Some("FALLBACK_TEST_KEY".to_string()),
        _ => None,
    })
    .unwrap();
    assert!(!format!("{fallback:?}").contains("FALLBACK_TEST_KEY"));

    // 3. Loopback mock server for company.json & corpCode.xml
    let (base_url, recorded) = spawn_mock_server(vec![
        MockReply::json_200(read_fixture("dart/company_exact_00000001.json")),
        MockReply::json_200(read_fixture("dart/opendart_error_013_nodata.json")),
        MockReply::json_200(read_fixture("dart/opendart_error_100_invalid_field.json")),
        MockReply {
            status: 403,
            content_type: "text/plain".to_string(),
            body: format!("Forbidden for crtfc_key={special_key}").into_bytes(),
        },
        MockReply::zip_200(read_fixture("dart/corp_code_valid.zip")),
        MockReply::xml_200(read_fixture("dart/corp_code_error_status_100.xml")),
        MockReply {
            status: 200,
            content_type: "application/octet-stream".to_string(),
            body: read_fixture("dart/corp_code_corrupt_not_zip.bin"),
        },
        MockReply::zip_200(read_fixture("dart/corp_code_bomb_high_ratio.zip")),
        MockReply::zip_200(read_fixture("dart/corp_code_bomb_multi_entry.zip")),
        MockReply::zip_200(read_fixture("dart/corp_code_traversal_entry.zip")),
    ])
    .await;

    let client = make_opendart_loopback_client(&base_url, dart_key);

    // Pre-flight invalid corp_code causes 0 HTTP requests
    for bad_code in ["", "1", "0000000a", "000000001", "０００００００１"] {
        let err = client.fetch_company(bad_code).await.unwrap_err();
        assert!(matches!(
            err,
            EgroupError::InvalidInput { ref field, .. } if field == "corp_code"
        ));
    }
    assert_eq!(recorded.lock().unwrap().len(), 0);

    // Pre-flight zero ZipLimits causes 0 HTTP requests
    let zero_limit_err = client
        .fetch_corp_code_zip(ZipLimits {
            max_entries: 0,
            ..ZipLimits::default()
        })
        .await
        .unwrap_err();
    assert!(matches!(
        zero_limit_err,
        EgroupError::ZipLimitExceeded { .. }
    ));
    assert_eq!(recorded.lock().unwrap().len(), 0);

    // company.json success
    let rec = client.fetch_company("00000001").await.unwrap();
    assert_eq!(rec.corp_code, "00000001");
    assert_eq!(rec.jurir_no.as_deref(), Some("0012345678901"));

    // company.json 013 & 100 errors
    let err_013 = client.fetch_company("00000001").await.unwrap_err();
    assert!(matches!(
        err_013,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "013"
    ));
    let err_100 = client.fetch_company("00000001").await.unwrap_err();
    assert!(matches!(
        err_100,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "100"
    ));

    // HTTP 403 AuthDenied with secret redaction
    let special_client = make_opendart_loopback_client(&base_url, special_key);
    let err_403 = special_client.fetch_company("00000001").await.unwrap_err();
    assert!(matches!(
        err_403,
        EgroupError::HttpAuthDenied { status: 403, .. }
    ));
    assert_no_secret_leaked(&err_403.to_string(), special_key);

    // corpCode.xml valid ZIP
    let corp_entries = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap();
    assert_eq!(corp_entries.len(), 9);

    // corpCode.xml HTTP 200 XML error detected BEFORE ZIP magic-byte check
    let xml_200_err = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap_err();
    assert!(matches!(
        xml_200_err,
        EgroupError::ServiceXmlError { ref result_code, .. } if result_code == "100"
    ));

    // corpCode.xml non-ZIP payload rejected with PK\x03\x04 magic-byte error
    let not_zip_err = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap_err();
    assert!(matches!(not_zip_err, EgroupError::Network(ref msg) if msg.contains("PK\\x03\\x04")));

    // corpCode.xml high-ratio ZIP bomb rejected under default ZipLimits (ratio=100)
    let bomb_ratio_err = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap_err();
    assert!(matches!(
        bomb_ratio_err,
        EgroupError::ZipLimitExceeded { .. }
    ));

    // corpCode.xml multi-entry archive (12 entries) rejected under default max_entries=10
    let multi_err = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap_err();
    assert!(matches!(multi_err, EgroupError::ZipLimitExceeded { .. }));

    // corpCode.xml traversal entry ../evil.xml rejected with PathViolation
    let trav_err = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap_err();
    assert!(matches!(trav_err, EgroupError::PathViolation { .. }));

    // Verify wire request paths and crtfc_key presence
    let reqs = recorded.lock().unwrap();
    assert_eq!(reqs.len(), 10);
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].path, "/company.json");
    assert!(reqs[0].raw_query.contains("corp_code=00000001"));
    assert!(reqs[0].raw_query.contains(&format!("crtfc_key={dart_key}")));
    assert_eq!(reqs[3].path, "/company.json");
    assert!(
        reqs[3]
            .raw_query
            .contains("crtfc_key=SYNTHETIC%2BKEY%2FTEST%3D01")
    );
    assert!(!reqs[3].raw_query.contains("%252B"));
    assert_eq!(reqs[4].path, "/corpCode.xml");
    assert!(reqs[4].raw_query.contains(&format!("crtfc_key={dart_key}")));
}

#[test]
fn t8_zip_spoofed_header_bomb_and_adversarial_entry_paths() {
    // 1. Spoofed-header ZIP bomb: declared size=16 bytes in LFH & CDH, actual deflated XML is ~100 KiB
    let payload_body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><result><list><corp_code>00000001</corp_code><corp_name>{}</corp_name></list></result>",
        "A".repeat(100_000)
    );
    let mut spoofed_zip = build_zip_with_single_entry(
        "CORPCODE.xml",
        payload_body.as_bytes(),
        CompressionMethod::Deflated,
    );

    // Patch LFH uncompressed size (offset 22..26 after PK\x03\x04)
    assert_eq!(&spoofed_zip[0..4], b"PK\x03\x04");
    let fake_size = 16u32.to_le_bytes();
    spoofed_zip[22..26].copy_from_slice(&fake_size);

    // Patch CDH uncompressed size (offset 24..28 after PK\x01\x02)
    let cdh_pos = spoofed_zip
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("CDH present");
    spoofed_zip[cdh_pos + 24..cdh_pos + 28].copy_from_slice(&fake_size);

    let err = parse_corp_code_zip_bytes(
        &spoofed_zip,
        ZipLimits {
            max_compressed_bytes: 1024 * 1024,
            max_uncompressed_bytes: 65_536,
            max_entries: 10,
            max_compression_ratio: 10_000,
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for spoofed-header bomb, got {err:?}"
    );

    // 2. Absolute UNIX path /etc/passwd, Windows drive C:\evil.xml, and backslash foo\bar.xml
    for bad_name in ["/etc/passwd", "C:\\evil.xml", "foo\\bar.xml"] {
        let placeholder = "X".repeat(bad_name.len());
        let mut zip_bytes =
            build_zip_with_single_entry(&placeholder, b"<result/>", CompressionMethod::Stored);
        replace_bytes_all(&mut zip_bytes, placeholder.as_bytes(), bad_name.as_bytes());

        let path_err = parse_corp_code_zip_bytes(&zip_bytes, ZipLimits::default()).unwrap_err();
        assert!(
            matches!(path_err, EgroupError::PathViolation { .. }),
            "expected PathViolation for '{bad_name}', got {path_err:?}"
        );
    }

    // 3. Lower limit checks on fixture multi-entry (max_entries = 4) and high-ratio (max_uncompressed_bytes = 65536)
    let multi_bytes = read_fixture("dart/corp_code_bomb_multi_entry.zip");
    assert!(matches!(
        parse_corp_code_zip_bytes(
            &multi_bytes,
            ZipLimits {
                max_entries: 4,
                ..ZipLimits::default()
            }
        ),
        Err(EgroupError::ZipLimitExceeded { .. })
    ));

    let ratio_bytes = read_fixture("dart/corp_code_bomb_high_ratio.zip");
    assert!(matches!(
        parse_corp_code_zip_bytes(
            &ratio_bytes,
            ZipLimits {
                max_uncompressed_bytes: 65_536,
                max_compression_ratio: 10_000,
                ..ZipLimits::default()
            }
        ),
        Err(EgroupError::ZipLimitExceeded { .. })
    ));
}

#[test]
fn t9_zip_compressed_size_upward_spoofing_rejected() {
    // Valid small deflate ZIP (~1-2 KB compressed, >200 KB uncompressed, valid CRC32 & uncompressed_size)
    let payload_body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><result><list><corp_code>00000001</corp_code><corp_name>{}</corp_name></list></result>",
        "A".repeat(250_000)
    );
    let mut spoofed_comp_zip = build_zip_with_single_entry(
        "CORPCODE.xml",
        payload_body.as_bytes(),
        CompressionMethod::Deflated,
    );
    assert!(
        spoofed_comp_zip.len() < 5_000,
        "expected compact deflated ZIP (~1-2 KB), got {} bytes",
        spoofed_comp_zip.len()
    );

    // Patch LFH & CDH compressed_size upward to 500_000 so header ratio appears < 1
    assert_eq!(&spoofed_comp_zip[0..4], b"PK\x03\x04");
    let cdh_pos = spoofed_comp_zip
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("CDH present");

    let spoofed_comp_le = 500_000u32.to_le_bytes();
    spoofed_comp_zip[18..22].copy_from_slice(&spoofed_comp_le);
    spoofed_comp_zip[cdh_pos + 20..cdh_pos + 24].copy_from_slice(&spoofed_comp_le);

    let err = parse_corp_code_zip_bytes(&spoofed_comp_zip, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(err, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for upward-spoofed compressed_size, got {err:?}"
    );

    // Also reject when BOTH compressed_size is spoofed upward AND uncompressed_size is spoofed downward
    let fake_uncomp_le = 16u32.to_le_bytes();
    spoofed_comp_zip[22..26].copy_from_slice(&fake_uncomp_le);
    spoofed_comp_zip[cdh_pos + 24..cdh_pos + 28].copy_from_slice(&fake_uncomp_le);

    let err_both = parse_corp_code_zip_bytes(&spoofed_comp_zip, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(err_both, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for dual-spoofed ZIP bomb, got {err_both:?}"
    );
}

#[test]
fn t10_op16_empty_or_omitted_cdpny_jurirno_never_falls_back_to_holding_jurirno() {
    let holding_dart =
        parse_dart_companies_json(&read_fixture("dart/companies_holding_bundle.json")).unwrap();

    // Case 1: Op 16 row with empty cdpnyJurirno="" alongside valid holding jurirno="9900000000010"
    let mut empty_cdpny = BTreeMap::new();
    empty_cdpny.insert("jurirno".to_string(), "9900000000010".to_string());
    empty_cdpny.insert("cdpnyJurirno".to_string(), String::new());
    empty_cdpny.insert("cdpnyNm".to_string(), "(주)외국자회사".to_string());
    empty_cdpny.insert("hldcpSeNm".to_string(), "자회사".to_string());

    // Case 2: Op 16 row with omitted cdpnyJurirno + cdpnyNm alongside valid holding jurirno
    let mut omitted_with_name = BTreeMap::new();
    omitted_with_name.insert("jurirno".to_string(), "9900000000010".to_string());
    omitted_with_name.insert("cdpnyNm".to_string(), "(주)외국자회사".to_string());

    // Case 3: Op 16 row with omitted cdpnyJurirno + hldcpSeNm + same name as holding company
    let mut omitted_with_hldcp_se = BTreeMap::new();
    omitted_with_hldcp_se.insert("jurirno".to_string(), "9900000000010".to_string());
    omitted_with_hldcp_se.insert("hldcpSeNm".to_string(), "자회사".to_string());
    omitted_with_hldcp_se.insert("cdpnyNm".to_string(), "(주)가상홀딩스".to_string());

    // Case 4: Op 16 row with omitted cdpnyJurirno + parentJurirno alongside valid holding jurirno
    let mut omitted_with_parent = BTreeMap::new();
    omitted_with_parent.insert("jurirno".to_string(), "9900000000010".to_string());
    omitted_with_parent.insert("parentJurirno".to_string(), "9900000000010".to_string());

    let report = join_ftc_with_dart(
        &[
            empty_cdpny,
            omitted_with_name,
            omitted_with_hldcp_se,
            omitted_with_parent,
        ],
        &holding_dart,
    );

    assert_eq!(report.total_ftc_records, 4);
    assert_eq!(report.unmatched_count, 4);
    assert_eq!(report.matched_exact_count, 0);
    assert_eq!(report.matched_renamed_count, 0);
    assert_eq!(report.ambiguous_duplicate_count, 0);

    for (idx, row) in report.rows.iter().enumerate() {
        assert_eq!(
            row.status,
            JoinStatus::Unmatched,
            "row {idx} unexpectedly matched: {row:?}"
        );
        assert!(
            row.matched_dart_records.is_empty(),
            "row {idx} unexpectedly populated matched_dart_records: {row:?}"
        );
    }
    assert_eq!(
        report.rows[0].ftc_jurirno_field.as_deref(),
        Some("cdpnyJurirno")
    );
    assert_eq!(report.rows[0].ftc_name.as_deref(), Some("(주)외국자회사"));
    assert_eq!(report.rows[1].ftc_name.as_deref(), Some("(주)외국자회사"));
    assert_eq!(report.rows[2].ftc_name.as_deref(), Some("(주)가상홀딩스"));
}

#[tokio::test]
async fn t11_http_error_body_redacts_secret_spanning_512_boundary() {
    let secret = "SYNTHETIC_SPAN_KEY_512_BOUNDARY_VALUE";
    let body_text = format!("{}{}{}", "X".repeat(500), secret, "Y".repeat(50));

    let (base_url, _recorded) = spawn_mock_server(vec![
        MockReply {
            status: 403,
            content_type: "text/plain".to_string(),
            body: body_text.clone().into_bytes(),
        },
        MockReply {
            status: 500,
            content_type: "text/plain".to_string(),
            body: body_text.into_bytes(),
        },
    ])
    .await;

    let client = make_opendart_loopback_client(&base_url, secret);

    let err_403 = client.fetch_company("00000001").await.unwrap_err();
    assert!(matches!(
        err_403,
        EgroupError::HttpAuthDenied { status: 403, .. }
    ));
    let msg_403 = err_403.to_string();
    assert_no_secret_leaked(&msg_403, secret);
    assert!(
        !msg_403.contains("SYNTHETIC_SPAN"),
        "unredacted prefix leaked across 512-char boundary in HTTP 403: {msg_403}"
    );
    assert!(msg_403.contains("[REDACTED]"));

    let err_500 = client.fetch_company("00000001").await.unwrap_err();
    assert!(matches!(err_500, EgroupError::Network(_)));
    let msg_500 = err_500.to_string();
    assert_no_secret_leaked(&msg_500, secret);
    assert!(
        !msg_500.contains("SYNTHETIC_SPAN"),
        "unredacted prefix leaked across 512-char boundary in HTTP 500: {msg_500}"
    );
    assert!(msg_500.contains("[REDACTED]"));
}

#[tokio::test]
async fn t12_opendart_xml_error_trailing_empty_and_unsupported_entity_redaction() {
    // 1. Trailing Event::Empty after </result> must be rejected consistently with Event::Start
    let trailing_empty = b"<result><status>100</status></result><extra/>";
    let trailing_err = parse_corp_code_zip_bytes(trailing_empty, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(
            trailing_err,
            EgroupError::XmlParse(ref msg) if msg.contains("unexpected trailing XML content")
        ),
        "expected XmlParse trailing content error, got {trailing_err:?}"
    );

    // 2. Unsupported XML entity in dart::parse_corp_code_xml_with_secrets redacts secrets
    let secret_str = "SYNTHETIC_ALNUM_KEY_01";
    let secret = SecretString::new(secret_str).expect("valid key");
    let dart_xml = format!(
        "<result><list><corp_code>00000001</corp_code><corp_name>&{secret_str};</corp_name></list></result>"
    );
    let dart_err = parse_corp_code_xml_with_secrets(dart_xml.as_bytes(), &[&secret]).unwrap_err();
    let dart_msg = dart_err.to_string();
    assert!(matches!(dart_err, EgroupError::XmlParse(_)));
    assert_no_secret_leaked(&dart_msg, secret_str);
    assert!(dart_msg.contains("[REDACTED]"));

    // 3. Unsupported XML entity in opendart::fetch_corp_code_zip XML error path redacts secrets
    let opendart_xml =
        format!("<result><status>100</status><message>&{secret_str};</message></result>");
    let (base_url, _recorded) =
        spawn_mock_server(vec![MockReply::xml_200(opendart_xml.into_bytes())]).await;
    let client = make_opendart_loopback_client(&base_url, secret_str);
    let opendart_err = client
        .fetch_corp_code_zip(ZipLimits::default())
        .await
        .unwrap_err();
    let opendart_msg = opendart_err.to_string();
    assert!(matches!(opendart_err, EgroupError::XmlParse(_)));
    assert_no_secret_leaked(&opendart_msg, secret_str);
    assert!(opendart_msg.contains("[REDACTED]"));
}
