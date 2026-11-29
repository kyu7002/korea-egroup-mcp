use korea_egroup_mcp::{
    DartJoinReport, JoinStatus, OperationId, all_operations, parse_ftc_records_bytes,
    sanitize_csv_cell,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const ALL_CLEARED_ENV_VARS: &[&str] = &[
    "EGROUP_API_KEY",
    "DATA_GO_KR_API_KEY",
    "DART_API_KEY",
    "OPENDART_API_KEY",
    "EGROUP_CACHE_DIR",
    "EGROUP_TEST_FTC_BASE_URL",
    "EGROUP_TEST_OPENDART_BASE_URL",
];

fn fixture_path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("e2e")
        .join(rel)
}

fn read_fixture(rel: &str) -> Vec<u8> {
    let p = fixture_path(rel);
    std::fs::read(&p).unwrap_or_else(|e| panic!("failed to read fixture {}: {e}", p.display()))
}

fn stage_fixture(root: &Path, fixture_rel: &str, dest_rel: &str) -> PathBuf {
    let bytes = read_fixture(fixture_rel);
    let dest = root.join(dest_rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).expect("create staged input dir");
    }
    std::fs::write(&dest, bytes).expect("write staged fixture");
    dest
}

fn base_cli_cmd(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
    cmd.current_dir(root);
    for var in ALL_CLEARED_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd
}

fn run_cli(root: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = base_cli_cmd(root);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn korea-egroup-mcp binary")
}

fn assert_zero_secret_leaks(output: &Output, secrets: &[&str]) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    for secret in secrets {
        assert!(
            !stdout.contains(secret),
            "stdout leaked secret '{secret}': {stdout}"
        );
        assert!(
            !stderr.contains(secret),
            "stderr leaked secret '{secret}': {stderr}"
        );
    }
}

#[test]
fn cli_operations_json_jsonl_csv_without_api_key() {
    let ws = TempDir::new().expect("tempdir");

    let out_json = run_cli(ws.path(), &["operations", "--format", "json"], &[]);
    assert!(
        out_json.status.success(),
        "operations json failed: {}",
        String::from_utf8_lossy(&out_json.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out_json.stdout).expect("valid operations JSON");
    assert_eq!(parsed["count"], 16);
    let ops = parsed["operations"].as_array().expect("operations array");
    assert_eq!(ops.len(), 16);
    assert!(
        ops.iter()
            .any(|o| o["operation_path"] == "holdingProgCompStusListApi"
                && o["data_id"] == "15091909")
    );
    assert!(ops.iter().any(|o| {
        o["operation_path"] == "innerQotaEqltrmCmprUnityListApi" && o["data_id"] == "15093666"
    }));
    assert!(ops.iter().any(|o| {
        o["operation_path"] == "innerQotaEqltrmCmprAssetsListApi" && o["data_id"] == "15093666"
    }));
    assert!(
        ops.iter()
            .any(|o| o["operation_path"] == "typeOfBusinessCompSttusListApi"
                && o["availability_cutoff"] == "202305")
    );

    let out_jsonl = run_cli(ws.path(), &["operations", "--format", "jsonl"], &[]);
    assert!(out_jsonl.status.success());
    let jsonl_str = String::from_utf8(out_jsonl.stdout).expect("utf8 jsonl");
    let lines: Vec<&str> = jsonl_str.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 16);
    for line in lines {
        let _: Value = serde_json::from_str(line).expect("valid jsonl line");
    }

    let out_csv = run_cli(ws.path(), &["operations", "--format", "csv"], &[]);
    assert!(out_csv.status.success());
    let mut rdr = csv::Reader::from_reader(out_csv.stdout.as_slice());
    let records: Vec<csv::StringRecord> =
        rdr.records().map(|r| r.expect("valid csv row")).collect();
    assert_eq!(records.len(), 16);
}

#[test]
fn cli_join_dart_xml_json_jsonl_and_all_four_statuses() {
    let ws = TempDir::new().expect("tempdir");
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/05_affi.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let out_json = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/05_affi.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(
        out_json.status.success(),
        "join-dart failed: {}",
        String::from_utf8_lossy(&out_json.stderr)
    );
    let report: DartJoinReport =
        serde_json::from_slice(&out_json.stdout).expect("valid DartJoinReport JSON");
    assert_eq!(report.total_ftc_records, 5);
    assert_eq!(report.matched_exact_count, 2);
    assert_eq!(report.matched_renamed_count, 1);
    assert_eq!(report.ambiguous_duplicate_count, 1);
    assert_eq!(report.unmatched_count, 1);
    assert_eq!(report.rows[0].status, JoinStatus::MatchedExact);
    assert_eq!(report.rows[0].matched_dart_records[0].corp_code, "00000001");
    assert_eq!(report.rows[1].status, JoinStatus::MatchedRenamed);
    assert_eq!(report.rows[2].status, JoinStatus::AmbiguousDuplicate);
    assert_eq!(report.rows[3].status, JoinStatus::Unmatched);
    assert!(report.rows[3].note.contains("auto-join"));
    assert_eq!(report.rows[4].status, JoinStatus::MatchedExact);

    // Test JSONL and CSV output formats on join-dart
    let out_jsonl = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/05_affi.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "jsonl",
        ],
        &[],
    );
    assert!(out_jsonl.status.success());
    let jsonl_str = String::from_utf8(out_jsonl.stdout).expect("utf8 jsonl");
    let lines: Vec<&str> = jsonl_str.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 6); // 1 summary + 5 rows
    for line in lines {
        let _: Value = serde_json::from_str(line).expect("valid join jsonl line");
    }

    let out_csv = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/05_affi.xml",
            "--dart-input",
            "inputs/dart.json",
            "--format",
            "csv",
        ],
        &[],
    );
    assert!(out_csv.status.success());
    let mut rdr = csv::Reader::from_reader(out_csv.stdout.as_slice());
    let rows: Vec<csv::StringRecord> = rdr
        .records()
        .map(|r| r.expect("valid join csv row"))
        .collect();
    assert_eq!(rows.len(), 5);

    // Also test parse_ftc_records_bytes with PaginatedResult JSON, raw JSON array, and JSONL
    let pag_json = serde_json::json!({
        "operation": "affiliationCompSttusListApi",
        "items": [
            {"jurirno": "0012345678901", "entrprsNm": "(주)합성알파"}
        ],
        "pages_fetched": 1,
        "reported_total_count": 1,
        "warnings": [],
        "provenance": {}
    });
    std::fs::write(
        ws.path().join("inputs/ftc_paginated.json"),
        serde_json::to_vec(&pag_json).unwrap(),
    )
    .unwrap();
    let out_from_json = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_paginated.json",
            "--dart-input",
            "inputs/dart.json",
        ],
        &[],
    );
    assert!(out_from_json.status.success());
    let rep_json: DartJoinReport = serde_json::from_slice(&out_from_json.stdout).unwrap();
    assert_eq!(rep_json.matched_exact_count, 1);

    let jsonl_input = concat!(
        "{\"record_type\":\"provenance\",\"provenance\":{},\"warnings\":[]}\n",
        "{\"record_type\":\"item\",\"operation\":\"affiliationCompSttusListApi\",\"data_id\":\"15091894\",\"item\":{\"jurirno\":\"0012345678901\",\"entrprsNm\":\"(주)합성알파\"}}\n"
    );
    std::fs::write(ws.path().join("inputs/ftc_stream.jsonl"), jsonl_input).unwrap();
    let out_from_jsonl = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/ftc_stream.jsonl",
            "--dart-input",
            "inputs/dart.json",
        ],
        &[],
    );
    assert!(out_from_jsonl.status.success());
    let rep_jsonl: DartJoinReport = serde_json::from_slice(&out_from_jsonl.stdout).unwrap();
    assert_eq!(rep_jsonl.matched_exact_count, 1);

    // Empty provenance-only JSONL stream parses to 0 records cleanly
    let empty_jsonl = b"{\"record_type\":\"provenance\",\"provenance\":{},\"warnings\":[]}\n";
    let empty_recs = parse_ftc_records_bytes(empty_jsonl, None).expect("empty provenance jsonl");
    assert!(empty_recs.is_empty());
}

#[test]
fn cli_join_dart_rejects_corpcode_xml_missing_file_and_path_traversal() {
    let ws = TempDir::new().expect("tempdir");
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/05_affi.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    let corpcode_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<result>
  <list>
    <corp_code>00000001</corp_code>
    <corp_name>(주)합성알파</corp_name>
  </list>
</result>"#
        .as_bytes();
    std::fs::write(ws.path().join("inputs/CORPCODE.xml"), corpcode_xml).unwrap();

    let bad_corpcode = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/05_affi.xml",
            "--dart-input",
            "inputs/CORPCODE.xml",
        ],
        &[],
    );
    assert!(!bad_corpcode.status.success());
    assert!(bad_corpcode.stdout.is_empty());
    let stderr_str = String::from_utf8_lossy(&bad_corpcode.stderr);
    assert!(stderr_str.contains("CORPCODE.xml") || stderr_str.contains("jurir_no"));

    let missing = run_cli(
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
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(!missing.stderr.is_empty());

    let traversal_cases = [
        "../outside.json",
        "..\\outside.json",
        "sub/../../escape.json",
        "/etc/passwd",
    ];
    for bad_path in traversal_cases {
        let out_ftc = run_cli(
            ws.path(),
            &[
                "join-dart",
                "--ftc-input",
                bad_path,
                "--dart-input",
                "inputs/dart.json",
            ],
            &[],
        );
        assert!(!out_ftc.status.success(), "should reject {bad_path}");
        assert!(out_ftc.stdout.is_empty());

        let out_write = run_cli(ws.path(), &["operations", "--output", bad_path], &[]);
        assert!(
            !out_write.status.success(),
            "should reject output {bad_path}"
        );
        assert!(out_write.stdout.is_empty());
    }
}

#[test]
fn cli_rejects_api_key_flags_and_scrubs_secrets() {
    let ws = TempDir::new().expect("tempdir");
    let dummy_ftc = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";
    let dummy_dart = "SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000";

    let cases: &[(&[&str], &[&str])] = &[
        (
            &["query", "publicYmListApi", "--api-key", dummy_ftc],
            &[dummy_ftc],
        ),
        (
            &[
                "query",
                "publicYmListApi",
                "--api-key=SYNTHETIC_DUMMY_KEY_DO_NOT_USE",
            ],
            &[dummy_ftc],
        ),
        (
            &["public-ym", "--service-key=SYNTHETIC_DUMMY_KEY_DO_NOT_USE"],
            &[dummy_ftc],
        ),
        (
            &[
                "lookup-dart",
                "company",
                "--corp-code",
                "00000001",
                "--dart-key=SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000",
            ],
            &[dummy_dart],
        ),
        (
            &[
                "lookup-dart",
                "corp-code",
                "--crtfc-key=SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000",
            ],
            &[dummy_dart],
        ),
        (
            &[
                "query",
                "appnGroupSttusListApi",
                "--serviceKey=SYNTHETIC_DUMMY_KEY_DO_NOT_USE",
            ],
            &[dummy_ftc],
        ),
        (
            &["query", "appnGroupSttusListApi", "--serviceKey", dummy_ftc],
            &[dummy_ftc],
        ),
        (
            &[
                "query",
                "appnGroupSttusListApi",
                "--service_key=SYNTHETIC_DUMMY_KEY_DO_NOT_USE",
            ],
            &[dummy_ftc],
        ),
        (
            &[
                "query",
                "appnGroupSttusListApi",
                "--api_key=SYNTHETIC_DUMMY_KEY_DO_NOT_USE",
            ],
            &[dummy_ftc],
        ),
        (
            &["query", "appnGroupSttusListApi", "--api_key", dummy_ftc],
            &[dummy_ftc],
        ),
        (
            &[
                "lookup-dart",
                "company",
                "--corp-code",
                "00000001",
                "--dart_key=SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000",
            ],
            &[dummy_dart],
        ),
        (
            &["lookup-dart", "corp-code", "--crtfc_key", dummy_dart],
            &[dummy_dart],
        ),
        (
            &[
                "lookup-dart",
                "corp-code",
                "--crtfc_key=SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000",
            ],
            &[dummy_dart],
        ),
        (
            &[
                "query",
                "appnGroupSttusListApi",
                "--serviceKey=SEC,RET_COMMA_LEAK_CHECK",
            ],
            &["SEC,RET_COMMA_LEAK_CHECK", "RET_COMMA_LEAK_CHECK"],
        ),
        (
            &["query", "appnGroupSttusListApi", "--API-KEY", dummy_ftc],
            &[dummy_ftc],
        ),
    ];

    for (args, secrets) in cases {
        let out = run_cli(ws.path(), args, &[]);
        assert!(!out.status.success(), "expected failure for {args:?}");
        assert!(out.stdout.is_empty(), "stdout must be empty on error");
        assert_zero_secret_leaks(&out, secrets);
    }
}

#[test]
fn cli_query_operation_resolution_and_mcp_stub_offline() {
    let ws = TempDir::new().expect("tempdir");

    // Neither positional nor --operation
    let none_given = run_cli(ws.path(), &["query"], &[]);
    assert!(!none_given.status.success());
    assert!(none_given.stdout.is_empty());

    // Both positional and --operation (mutually exclusive)
    let both_given = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--operation",
            "appnGroupSttusListApi",
        ],
        &[],
    );
    assert!(!both_given.status.success());
    assert!(both_given.stdout.is_empty());

    // Unknown typo holdingProgCompSttusListApi (double t) MUST fail
    let typo_op = run_cli(
        ws.path(),
        &[
            "query",
            "holdingProgCompSttusListApi",
            "--presentn-ym",
            "202412",
        ],
        &[("EGROUP_API_KEY", "SYNTHETIC_DUMMY_KEY_DO_NOT_USE")],
    );
    assert!(!typo_op.status.success());
    assert!(typo_op.stdout.is_empty());
    assert!(String::from_utf8_lossy(&typo_op.stderr).contains("unknown operation"));

    // Ambiguous service_path innerQotaEqltrmCmprList MUST fail
    let ambiguous = run_cli(
        ws.path(),
        &["query", "innerQotaEqltrmCmprList"],
        &[("EGROUP_API_KEY", "SYNTHETIC_DUMMY_KEY_DO_NOT_USE")],
    );
    assert!(!ambiguous.status.success());
    assert!(ambiguous.stdout.is_empty());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("ambiguous"));

    // mcp on immediate empty stdin EOF exits non-zero with 0-byte stdout and stderr diagnostic
    let mcp = run_cli(ws.path(), &["mcp"], &[]);
    assert!(!mcp.status.success());
    assert!(mcp.stdout.is_empty());
    assert!(!mcp.stderr.is_empty());
}

#[test]
fn unit_sanitize_csv_cell_formula_injection_and_negative_preservation() {
    // Formula payloads neutralized
    assert_eq!(sanitize_csv_cell("=CMD('calc')"), "'=CMD('calc')");
    assert_eq!(sanitize_csv_cell("+1+1"), "'+1+1");
    assert_eq!(sanitize_csv_cell("-2+3"), "'-2+3");
    assert_eq!(sanitize_csv_cell("@SUM(A1:A2)"), "'@SUM(A1:A2)");
    assert_eq!(sanitize_csv_cell("\t=1+1"), "'\t=1+1");
    assert_eq!(
        sanitize_csv_cell("\r=HYPERLINK(\"https://untrusted.example.invalid\")"),
        "'\r=HYPERLINK(\"https://untrusted.example.invalid\")"
    );
    assert_eq!(sanitize_csv_cell("\n=1+1"), "'\n=1+1");
    assert_eq!(sanitize_csv_cell("\x01=1+1"), "'\x01=1+1");
    assert_eq!(sanitize_csv_cell("  =1+1"), "'  =1+1");
    assert_eq!(sanitize_csv_cell("  +1+1"), "'  +1+1");
    assert_eq!(sanitize_csv_cell("  @SUM(A1)"), "'  @SUM(A1)");
    assert_eq!(sanitize_csv_cell(" -123"), "' -123");
    assert_eq!(sanitize_csv_cell("-@SUM(A1)"), "'-@SUM(A1)");
    assert_eq!(sanitize_csv_cell("- 123"), "'- 123");

    // Legitimate pure negative numbers and standalone dash preserved
    assert_eq!(sanitize_csv_cell("-1234"), "-1234");
    assert_eq!(sanitize_csv_cell("-12.34"), "-12.34");
    assert_eq!(sanitize_csv_cell("-9,876.50"), "-9,876.50");
    assert_eq!(sanitize_csv_cell("-1,234"), "-1,234");
    assert_eq!(sanitize_csv_cell("-"), "-");
    assert_eq!(sanitize_csv_cell(""), "");
    assert_eq!(sanitize_csv_cell("1,234,567"), "1,234,567");
    assert_eq!(sanitize_csv_cell("0012345678901"), "0012345678901");
    assert_eq!(all_operations().len(), 16);
    assert_eq!(
        OperationId::HoldingProgCompStusList.as_str(),
        "holdingProgCompStusListApi"
    );
}

#[cfg(feature = "test-loopback")]
mod loopback {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
        raw_query: String,
        query_params: Vec<(String, String)>,
    }

    #[derive(Debug, Clone)]
    struct MockResponse {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl MockResponse {
        fn xml(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![(
                    "Content-Type".into(),
                    "application/xml; charset=utf-8".into(),
                )],
                body,
            }
        }

        fn json(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![(
                    "Content-Type".into(),
                    "application/json; charset=utf-8".into(),
                )],
                body,
            }
        }

        fn zip(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![("Content-Type".into(), "application/zip".into())],
                body,
            }
        }
    }

    struct MockServer {
        base_url: String,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
        shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(&RecordedRequest) -> MockResponse + Send + Sync + 'static,
        {
            let (addr_tx, addr_rx) = std::sync::mpsc::channel();
            let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let requests_clone = Arc::clone(&requests);
            let handler = Arc::new(handler);

            let handle = std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("mock runtime");
                rt.block_on(async move {
                    let listener = TcpListener::bind("127.0.0.1:0")
                        .await
                        .expect("bind loopback");
                    let addr = listener.local_addr().expect("local addr");
                    let _ = addr_tx.send(format!("http://{addr}"));

                    loop {
                        tokio::select! {
                            _ = &mut shutdown_rx => break,
                            accepted = listener.accept() => {
                                let Ok((mut socket, _)) = accepted else { break };
                                let req_log = Arc::clone(&requests_clone);
                                let h = Arc::clone(&handler);
                                tokio::spawn(async move {
                                    let mut buf = Vec::with_capacity(4096);
                                    let mut chunk = [0u8; 1024];
                                    loop {
                                        let Ok(n) = socket.read(&mut chunk).await else { return };
                                        if n == 0 { break; }
                                        buf.extend_from_slice(&chunk[..n]);
                                        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 65536 {
                                            break;
                                        }
                                    }
                                    let req_text = String::from_utf8_lossy(&buf);
                                    let first_line = req_text.lines().next().unwrap_or("");
                                    let mut parts = first_line.split_whitespace();
                                    let method = parts.next().unwrap_or("GET").to_string();
                                    let target = parts.next().unwrap_or("/");
                                    let (path, raw_query) = match target.split_once('?') {
                                        Some((p, q)) => (p.to_string(), q.to_string()),
                                        None => (target.to_string(), String::new()),
                                    };
                                    let query_params: Vec<(String, String)> = raw_query
                                        .split('&')
                                        .filter(|p| !p.is_empty())
                                        .map(|pair| match pair.split_once('=') {
                                            Some((k, v)) => (k.to_string(), v.to_string()),
                                            None => (pair.to_string(), String::new()),
                                        })
                                        .collect();

                                    let recorded = RecordedRequest {
                                        method,
                                        path,
                                        raw_query,
                                        query_params,
                                    };
                                    req_log.lock().unwrap().push(recorded.clone());

                                    let resp = h(&recorded);
                                    let reason = match resp.status {
                                        200 => "OK",
                                        302 => "Found",
                                        400 => "Bad Request",
                                        401 => "Unauthorized",
                                        403 => "Forbidden",
                                        503 => "Service Unavailable",
                                        _ => "Status",
                                    };
                                    let mut header_bytes = format!(
                                        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                                        resp.status,
                                        reason,
                                        resp.body.len()
                                    );
                                    for (k, v) in &resp.headers {
                                        header_bytes.push_str(&format!("{k}: {v}\r\n"));
                                    }
                                    header_bytes.push_str("\r\n");

                                    let _ = socket.write_all(header_bytes.as_bytes()).await;
                                    let _ = socket.write_all(&resp.body).await;
                                    let _ = socket.shutdown().await;
                                });
                            }
                        }
                    }
                });
            });

            let base_url = addr_rx.recv().expect("mock base url");
            Self {
                base_url,
                requests,
                shutdown_tx: Some(shutdown_tx),
                handle: Some(handle),
            }
        }

        fn recorded(&self) -> Vec<RecordedRequest> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            if let Some(tx) = self.shutdown_tx.take() {
                let _ = tx.send(());
            }
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    #[test]
    fn cli_e2e_public_ym_and_url_exceptions_and_service_key_casing() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let mock = MockServer::start(|req| match req.path.as_str() {
            "/publicYmList/publicYmListApi" => {
                MockResponse::xml(read_fixture("ftc/flat/01_publicYmList.xml"))
            }
            "/appnGroupSttusList/appnGroupSttusListApi" => {
                MockResponse::xml(read_fixture("ftc/flat/02_appnGroupSttusList.xml"))
            }
            "/tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi" => {
                MockResponse::xml(read_fixture("ftc/flat/10_tyAssetsRentDelngDtlsList.xml"))
            }
            "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi" => {
                MockResponse::xml(read_fixture("ftc/flat/13_innerQotaEqltrmCmprUnityList.xml"))
            }
            "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi" => MockResponse::xml(
                read_fixture("ftc/flat/14_innerQotaEqltrmCmprAssetsList.xml"),
            ),
            "/holdingProgCompSttusList/holdingProgCompStusListApi" => {
                MockResponse::xml(read_fixture("ftc/flat/16_holdingProgCompStusList.xml"))
            }
            _ => MockResponse {
                status: 400,
                headers: vec![],
                body: read_fixture("ftc/errors/http_400_url_exception_wrong_sttus_12.xml"),
            },
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. public-ym JSON/JSONL/CSV
        let out_ym = run_cli(ws.path(), &["public-ym", "--format", "json"], &envs);
        assert!(out_ym.status.success());
        assert_zero_secret_leaks(&out_ym, &[dummy_key]);
        let ym_val: Value = serde_json::from_slice(&out_ym.stdout).unwrap();
        assert_eq!(ym_val["operation"], "publicYmListApi");
        assert!(!ym_val["items"].as_array().unwrap().is_empty());

        // 2. ServiceKey (uppercase) vs serviceKey (lowercase) + --operation flag + URL exceptions
        let out_op2 = run_cli(
            ws.path(),
            &[
                "query",
                "--operation",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &envs,
        );
        assert!(out_op2.status.success());
        assert_zero_secret_leaks(&out_op2, &[dummy_key]);

        let out_op10 = run_cli(ws.path(), &["query", "tyAssetsRentDelngDtlsListApi"], &envs);
        assert!(out_op10.status.success());

        let out_op13 = run_cli(
            ws.path(),
            &[
                "query",
                "innerQotaEqltrmCmprUnityListApi",
                "--unity-grup-code",
                "K9000001",
            ],
            &envs,
        );
        assert!(out_op13.status.success());

        let out_op14 = run_cli(
            ws.path(),
            &[
                "query",
                "innerQotaEqltrmCmprAssetsListApi",
                "--presentn-ym",
                "202409",
            ],
            &envs,
        );
        assert!(out_op14.status.success());

        let out_op16 = run_cli(
            ws.path(),
            &[
                "query",
                "holdingProgCompStusListApi",
                "--presentn-ym",
                "202412",
            ],
            &envs,
        );
        assert!(out_op16.status.success());

        // Typo holdingProgCompSttusListApi (double t) MUST fail with 0 extra requests
        let reqs_before_typo = mock.recorded().len();
        let out_typo = run_cli(
            ws.path(),
            &[
                "query",
                "holdingProgCompSttusListApi",
                "--presentn-ym",
                "202412",
            ],
            &envs,
        );
        assert!(!out_typo.status.success());
        assert!(out_typo.stdout.is_empty());
        assert_eq!(mock.recorded().len(), reqs_before_typo);

        let recorded = mock.recorded();
        let op2_req = recorded
            .iter()
            .find(|r| r.path == "/appnGroupSttusList/appnGroupSttusListApi")
            .expect("op2 request");
        assert_eq!(op2_req.method, "GET");
        assert!(op2_req.raw_query.contains("ServiceKey="));
        assert!(
            op2_req
                .query_params
                .iter()
                .any(|(k, v)| k == "presentnYear" && v == "202505")
        );

        let op10_req = recorded
            .iter()
            .find(|r| r.path == "/tyAssetsRentDelngDtlsList/tyAssetsRentDelngDtlsListApi")
            .expect("op10 request");
        assert_eq!(op10_req.method, "GET");
        assert!(op10_req.raw_query.contains("serviceKey="));

        let op16_req = recorded
            .iter()
            .find(|r| r.path == "/holdingProgCompSttusList/holdingProgCompStusListApi")
            .expect("op16 request");
        assert_eq!(op16_req.method, "GET");
        assert!(op16_req.raw_query.contains("serviceKey="));
    }

    #[test]
    fn cli_e2e_zero_double_encoding_and_secret_redaction() {
        let ws = TempDir::new().expect("tempdir");
        let raw_special_key = "SYNTHETIC+KEY/TEST=01";
        let pre_encoded_key = "SYNTHETIC%2BKEY%2FTEST%3D01";

        let mock = MockServer::start(|_| MockResponse {
            status: 403,
            headers: vec![(
                "Content-Type".into(),
                "application/xml; charset=utf-8".into(),
            )],
            body: read_fixture("ftc/errors/http_403_unregistered_key_30.xml"),
        });

        for key in [raw_special_key, pre_encoded_key] {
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
                    ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
                ],
            );
            assert!(!out.status.success());
            assert!(out.stdout.is_empty());
            assert_zero_secret_leaks(
                &out,
                &[raw_special_key, pre_encoded_key, "%2B", "%2F", "%3D"],
            );
        }

        let recorded = mock.recorded();
        assert_eq!(recorded.len(), 2);
        for req in &recorded {
            assert!(
                !req.raw_query.contains("%252B")
                    && !req.raw_query.contains("%252F")
                    && !req.raw_query.contains("%253D"),
                "double-encoded query detected: {}",
                req.raw_query
            );
        }
    }

    #[test]
    fn cli_e2e_error_classification_and_empty_results() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_FALLBACK_KEY_0002";

        let mock = MockServer::start(|req| match req.path.as_str() {
            "/appnGroupSttusList/appnGroupSttusListApi" => {
                MockResponse::xml(read_fixture("ftc/errors/empty_normal_totalCount_0.xml"))
            }
            "/typeOfBusinessCompSttusList/typeOfBusinessCompSttusListApi" => {
                MockResponse::xml(read_fixture("ftc/errors/15091902_post_202305_empty.xml"))
            }
            "/appnGroupAssetsList/appnGroupAssetsListApi" => MockResponse {
                status: 401,
                headers: vec![],
                body: read_fixture("ftc/errors/http_401_missing_key.txt"),
            },
            "/appnGroupAffiList/appnGroupAffiListApi" => MockResponse {
                status: 403,
                headers: vec![],
                body: read_fixture("ftc/errors/http_403_unregistered_key_30.xml"),
            },
            "/affiliationCompSttusList/affiliationCompSttusListApi" => MockResponse::xml(
                read_fixture("ftc/errors/service_error_10_invalid_param.xml"),
            ),
            "/executiveCompSttusList/executiveCompSttusListApi" => MockResponse {
                status: 200,
                headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
                body: read_fixture("ftc/errors/http_200_html_error_page.html"),
            },
            "/financeCompSttusList/financeCompSttusListApi" => {
                MockResponse::xml(read_fixture("ftc/edge/oversized_xml_2mb.xml"))
            }
            _ => MockResponse::xml(read_fixture("ftc/errors/gateway_error_22_rate_limit.xml")),
        });

        let envs = [
            ("DATA_GO_KR_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. totalCount == 0 -> Exit 0 across json, jsonl, csv
        for fmt in ["json", "jsonl", "csv"] {
            let out = run_cli(
                ws.path(),
                &[
                    "query",
                    "appnGroupSttusListApi",
                    "--presentn-year",
                    "202505",
                    "--format",
                    fmt,
                ],
                &envs,
            );
            assert!(out.status.success(), "empty result failed for {fmt}");
            if fmt == "jsonl" {
                let s = String::from_utf8_lossy(&out.stdout);
                let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
                assert_eq!(lines.len(), 1);
                let v: Value = serde_json::from_str(lines[0]).unwrap();
                assert_eq!(v["record_type"], "provenance");
            }
        }

        // 2. 15091902 post-202305 -> Exit 0 + warning in provenance & stderr
        let out_1902 = run_cli(
            ws.path(),
            &[
                "query",
                "typeOfBusinessCompSttusListApi",
                "--presentn-year",
                "202405",
            ],
            &envs,
        );
        assert!(out_1902.status.success());
        let val_1902: Value = serde_json::from_slice(&out_1902.stdout).unwrap();
        assert!(val_1902["items"].as_array().unwrap().is_empty());
        assert!(!val_1902["warnings"].as_array().unwrap().is_empty());
        assert!(String::from_utf8_lossy(&out_1902.stderr).contains("202305"));

        // 3. HTTP 401 vs 403 vs Service XML error vs HTML vs oversized
        let out_401 = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupAssetsListApi",
                "--presentn-year",
                "202505",
            ],
            &envs,
        );
        assert!(!out_401.status.success());
        assert!(out_401.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_401.stderr).contains("401"));

        let out_403 = run_cli(
            ws.path(),
            &["query", "appnGroupAffiListApi", "--presentn-year", "202505"],
            &envs,
        );
        assert!(!out_403.status.success());
        assert!(out_403.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_403.stderr).contains("403"));

        let out_svc = run_cli(
            ws.path(),
            &[
                "query",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &envs,
        );
        assert!(!out_svc.status.success());
        assert!(out_svc.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_svc.stderr).contains("resultCode=10"));

        let out_html = run_cli(
            ws.path(),
            &[
                "query",
                "executiveCompSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &envs,
        );
        assert!(!out_html.status.success());
        assert!(out_html.stdout.is_empty());

        let out_large = run_cli(
            ws.path(),
            &[
                "query",
                "financeCompSttusListApi",
                "--presentn-year",
                "202505",
                "--max-response-bytes",
                "65536",
            ],
            &envs,
        );
        assert!(!out_large.status.success());
        assert!(out_large.stdout.is_empty());
    }

    #[test]
    fn cli_e2e_pagination_budget_and_anomalies() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let queue = Arc::new(Mutex::new(VecDeque::from(vec![
            read_fixture("ftc/edge/page_1_of_2.xml"),
            read_fixture("ftc/edge/page_2_of_2.xml"),
        ])));
        let queue_clone = Arc::clone(&queue);

        let mock = MockServer::start(move |_| {
            let body = queue_clone
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| read_fixture("ftc/edge/page_2_of_2.xml"));
            MockResponse::xml(body)
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        let out_ok = run_cli(
            ws.path(),
            &[
                "query",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
                "--all-pages",
            ],
            &envs,
        );
        assert!(out_ok.status.success());
        let val: Value = serde_json::from_slice(&out_ok.stdout).unwrap();
        assert_eq!(val["items"].as_array().unwrap().len(), 3);
        assert_eq!(val["pages_fetched"], 2);
        assert_eq!(mock.recorded().len(), 2);

        // Budget exceed test: --max-pages 1 on 2-page dataset
        {
            let mut q = queue.lock().unwrap();
            q.clear();
            q.push_back(read_fixture("ftc/edge/page_1_of_2.xml"));
            q.push_back(read_fixture("ftc/edge/page_2_of_2.xml"));
        }
        let before = mock.recorded().len();
        let out_budget = run_cli(
            ws.path(),
            &[
                "query",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
                "--all-pages",
                "--max-pages",
                "1",
            ],
            &envs,
        );
        assert!(!out_budget.status.success());
        assert!(out_budget.stdout.is_empty());
        assert!(mock.recorded().len() - before <= 1);
    }

    #[test]
    fn cli_e2e_csv_formula_injection_and_lossless_preservation() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let mock = MockServer::start(|req| match req.path.as_str() {
            "/affiliationCompSttusList/affiliationCompSttusListApi" => {
                MockResponse::xml(read_fixture("security/csv_formula_injection_affi.xml"))
            }
            "/financeCompSttusList/financeCompSttusListApi" => {
                MockResponse::xml(read_fixture("ftc/edge/comma_and_leading_zeros_finance.xml"))
            }
            _ => MockResponse::xml(read_fixture("ftc/errors/empty_normal_totalCount_0.xml")),
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. Formula injection CSV
        let out_inj = run_cli(
            ws.path(),
            &[
                "query",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--format",
                "csv",
            ],
            &envs,
        );
        assert!(out_inj.status.success());
        let mut rdr = csv::Reader::from_reader(out_inj.stdout.as_slice());
        let headers = rdr.headers().unwrap().clone();
        let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
        assert_eq!(rows.len(), 2);

        let col = |name: &str| headers.iter().position(|h| h == name).unwrap();
        assert_eq!(&rows[0][col("unityGrupNm")], "'-2+3");
        assert_eq!(&rows[0][col("entrprsNm")], "'=CMD('calc')");
        assert_eq!(&rows[0][col("rprsntvNm")], "'+1+1");
        assert_eq!(&rows[0][col("indutyNm")], "'@SUM(A1:A2)");
        assert_eq!(&rows[0][col("ordtmEmplyCo")], "'\t=1+1");
        assert_eq!(&rows[1][col("unityGrupNm")], "합성,테스트 \"인용\" 그룹");
        assert_eq!(
            &rows[1][col("entrprsNm")],
            "'\n=HYPERLINK(\"https://untrusted.example.invalid\")"
        );
        assert_eq!(&rows[1][col("indutyNm")], "일반, 소프트웨어");

        // 2. Lossless commas, leading zeros, and negative numbers in JSON & CSV
        let out_fin_json = run_cli(
            ws.path(),
            &[
                "query",
                "financeCompSttusListApi",
                "--presentn-year",
                "202505",
                "--format",
                "json",
            ],
            &envs,
        );
        assert!(out_fin_json.status.success());
        let val: Value = serde_json::from_slice(&out_fin_json.stdout).unwrap();
        assert_eq!(val["items"][0]["jurirno"], "0012345678901");
        assert_eq!(val["items"][0]["bizrno"], "0012345678");
        assert_eq!(val["items"][0]["assetsTotamt"], "1,234,567");
        assert_eq!(val["items"][0]["caplAmount"], "00012345");
        assert_eq!(val["items"][0]["thstrmNtpfAmount"], "-9,876.50");
        assert_eq!(val["items"][1]["caplAmount"], "-1,234");
        assert_eq!(val["items"][1]["thstrmNtpfAmount"], "-");
        // Non-mutating parsed_decimals present without overwriting items
        assert_eq!(val["parsed_decimals"][0]["assetsTotamt"], "1234567");
        assert_eq!(val["parsed_decimals"][0]["thstrmNtpfAmount"], "-9876.50");

        let out_fin_csv = run_cli(
            ws.path(),
            &[
                "query",
                "financeCompSttusListApi",
                "--presentn-year",
                "202505",
                "--format",
                "csv",
            ],
            &envs,
        );
        assert!(out_fin_csv.status.success());
        let mut fin_rdr = csv::Reader::from_reader(out_fin_csv.stdout.as_slice());
        let fin_headers = fin_rdr.headers().unwrap().clone();
        let fin_rows: Vec<csv::StringRecord> = fin_rdr.records().map(|r| r.unwrap()).collect();
        let fcol = |name: &str| fin_headers.iter().position(|h| h == name).unwrap();
        assert_eq!(&fin_rows[0][fcol("jurirno")], "0012345678901");
        assert_eq!(&fin_rows[0][fcol("assetsTotamt")], "1,234,567");
        assert_eq!(&fin_rows[0][fcol("thstrmNtpfAmount")], "-9,876.50");
        assert_eq!(&fin_rows[1][fcol("caplAmount")], "-1,234");
        assert_eq!(&fin_rows[1][fcol("thstrmNtpfAmount")], "-");
    }

    #[test]
    fn cli_e2e_cache_dir_and_manifest_and_path_traversal() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let mock = MockServer::start(|_| {
            MockResponse::xml(read_fixture("ftc/flat/02_appnGroupSttusList.xml"))
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. Default run without cache dir creates nothing
        let out_no_cache = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &envs,
        );
        assert!(out_no_cache.status.success());
        assert_eq!(std::fs::read_dir(ws.path()).unwrap().count(), 0);

        // 2. --cache-dir cache_run writes raw/, derived/, manifest.jsonl with zero secret leaks
        let out_cached = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--cache-dir",
                "cache_run",
            ],
            &envs,
        );
        assert!(out_cached.status.success());
        assert!(ws.path().join("cache_run/raw").is_dir());
        assert!(ws.path().join("cache_run/derived").is_dir());
        let manifest_path = ws.path().join("cache_run/manifest.jsonl");
        assert!(manifest_path.is_file());
        let manifest_text = std::fs::read_to_string(&manifest_path).unwrap();
        assert!(!manifest_text.contains(dummy_key));
        for line in manifest_text.lines().filter(|l| !l.trim().is_empty()) {
            let entry: Value = serde_json::from_str(line).unwrap();
            assert!(entry["sha256"].as_str().unwrap().len() == 64);
            assert!(!entry["redacted_url"].as_str().unwrap().contains(dummy_key));
        }

        // Second run with same cache_run hits disk cache -> 0 new HTTP requests!
        let reqs_before_hit = mock.recorded().len();
        let out_hit = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--cache-dir",
                "cache_run",
            ],
            &envs,
        );
        assert!(out_hit.status.success());
        assert_eq!(mock.recorded().len(), reqs_before_hit);
        let hit_val: Value = serde_json::from_slice(&out_hit.stdout).unwrap();
        assert_eq!(hit_val["provenance"]["cache_hit"], true);

        // 3. EGROUP_CACHE_DIR env var works inside workspace
        let out_env_cache = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", dummy_key),
                ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
                ("EGROUP_CACHE_DIR", "cache_env"),
            ],
        );
        assert!(out_env_cache.status.success());
        assert!(ws.path().join("cache_env/manifest.jsonl").is_file());

        // 4. Traversal --cache-dir rejected pre-flight with 0 HTTP requests
        let reqs_before_trav = mock.recorded().len();
        let out_trav = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--cache-dir",
                "../outside",
            ],
            &envs,
        );
        assert!(!out_trav.status.success());
        assert!(out_trav.stdout.is_empty());
        assert_eq!(mock.recorded().len(), reqs_before_trav);
    }

    #[test]
    fn cli_e2e_lookup_dart_pipeline_and_corp_code_zip() {
        let ws = TempDir::new().expect("tempdir");
        let dart_key = "SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000";
        stage_fixture(
            ws.path(),
            "ftc/flat/05_affiliationCompSttusList.xml",
            "inputs/05_affi.xml",
        );

        let zip_mode = Arc::new(Mutex::new("valid"));
        let zip_mode_clone = Arc::clone(&zip_mode);

        let mock = MockServer::start(move |req| match req.path.as_str() {
            "/company.json" => MockResponse::json(read_fixture("dart/company_exact_00000001.json")),
            "/corpCode.xml" => match *zip_mode_clone.lock().unwrap() {
                "valid" => MockResponse::zip(read_fixture("dart/corp_code_valid.zip")),
                "multi_entry" => {
                    MockResponse::zip(read_fixture("dart/corp_code_bomb_multi_entry.zip"))
                }
                "high_ratio" => {
                    MockResponse::zip(read_fixture("dart/corp_code_bomb_high_ratio.zip"))
                }
                _ => MockResponse::xml(read_fixture("dart/corp_code_error_status_100.xml")),
            },
            _ => MockResponse {
                status: 404,
                headers: vec![],
                body: Vec::new(),
            },
        });

        let envs = [
            ("DART_API_KEY", dart_key),
            ("EGROUP_TEST_OPENDART_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. lookup-dart company -> --output -> join-dart pipeline!
        let out_company = run_cli(
            ws.path(),
            &[
                "lookup-dart",
                "company",
                "--corp-code",
                "00000001",
                "--format",
                "json",
                "--output",
                "inputs/dart_company_00000001.json",
            ],
            &envs,
        );
        assert!(out_company.status.success());
        assert!(out_company.stdout.is_empty());
        assert_zero_secret_leaks(&out_company, &[dart_key]);

        let out_join = run_cli(
            ws.path(),
            &[
                "join-dart",
                "--ftc-input",
                "inputs/05_affi.xml",
                "--dart-input",
                "inputs/dart_company_00000001.json",
                "--format",
                "json",
            ],
            &[],
        );
        assert!(out_join.status.success());
        let report: DartJoinReport = serde_json::from_slice(&out_join.stdout).unwrap();
        assert_eq!(report.matched_exact_count, 1);
        assert_eq!(
            report.rows[0].matched_dart_records[0].jurir_no.as_deref(),
            Some("0012345678901")
        );

        // 2. lookup-dart corp-code with --query filtering
        let out_corp = run_cli(
            ws.path(),
            &[
                "lookup-dart",
                "corp-code",
                "--query",
                "합성알파",
                "--format",
                "json",
            ],
            &envs,
        );
        assert!(out_corp.status.success());
        assert_zero_secret_leaks(&out_corp, &[dart_key]);
        let corp_val: Value = serde_json::from_slice(&out_corp.stdout).unwrap();
        assert_eq!(corp_val["total_count"], 9);
        assert_eq!(corp_val["filtered_count"], 1);
        assert_eq!(corp_val["entries"][0]["corp_code"], "00000001");

        // 3. ZIP multi-entry bomb rejected
        *zip_mode.lock().unwrap() = "multi_entry";
        let out_multi = run_cli(
            ws.path(),
            &["lookup-dart", "corp-code", "--max-zip-entries", "4"],
            &envs,
        );
        assert!(!out_multi.status.success());
        assert!(out_multi.stdout.is_empty());

        // 4. ZIP high compression ratio bomb rejected
        *zip_mode.lock().unwrap() = "high_ratio";
        let out_ratio = run_cli(
            ws.path(),
            &[
                "lookup-dart",
                "corp-code",
                "--max-zip-uncompressed-bytes",
                "65536",
            ],
            &envs,
        );
        assert!(!out_ratio.status.success());
        assert!(out_ratio.stdout.is_empty());

        // 5. HTTP 200 XML error in corpCode.xml rejected
        *zip_mode.lock().unwrap() = "xml_error";
        let out_xml_err = run_cli(ws.path(), &["lookup-dart", "corp-code"], &envs);
        assert!(!out_xml_err.status.success());
        assert!(out_xml_err.stdout.is_empty());
    }

    #[test]
    fn cli_e2e_redirect_trap_and_disallowed_hosts_zero_requests() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let trap = MockServer::start(|_| MockResponse::xml(Vec::new()));
        let trap_target = format!("{}/exfiltrate?ServiceKey=leaked", trap.base_url);
        let primary = MockServer::start(move |_| MockResponse {
            status: 302,
            headers: vec![("Location".into(), trap_target.clone())],
            body: Vec::new(),
        });

        let out_redir = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", dummy_key),
                ("EGROUP_TEST_FTC_BASE_URL", primary.base_url.as_str()),
            ],
        );
        assert!(!out_redir.status.success());
        assert!(out_redir.stdout.is_empty());
        assert_eq!(trap.recorded().len(), 0);
        assert_zero_secret_leaks(&out_redir, &[dummy_key]);

        for bad_url in [
            "http://evil.example.invalid",
            "https://evil.example.invalid",
        ] {
            let out_bad_host = run_cli(
                ws.path(),
                &[
                    "query",
                    "appnGroupSttusListApi",
                    "--presentn-year",
                    "202505",
                ],
                &[
                    ("EGROUP_API_KEY", dummy_key),
                    ("EGROUP_TEST_FTC_BASE_URL", bad_url),
                ],
            );
            assert!(!out_bad_host.status.success());
            assert!(out_bad_host.stdout.is_empty());
            assert_zero_secret_leaks(&out_bad_host, &[dummy_key]);
        }
    }

    #[test]
    fn cli_e2e_public_ym_page_flags_freshness_and_pagination_anomalies() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let queue_clone = Arc::clone(&queue);

        let mock = MockServer::start(move |req| {
            if req.path == "/publicYmList/publicYmListApi" {
                return MockResponse::xml(read_fixture("ftc/flat/01_publicYmList.xml"));
            }
            let body = queue_clone
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| read_fixture("ftc/errors/empty_normal_totalCount_0.xml"));
            MockResponse::xml(body)
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. public-ym --check-ym 199901 emits warning while exiting 0
        let out_check_ym = run_cli(
            ws.path(),
            &["public-ym", "--page-no", "1", "--check-ym", "199901"],
            &envs,
        );
        assert!(out_check_ym.status.success());
        let ym_val: Value = serde_json::from_slice(&out_check_ym.stdout).unwrap();
        assert!(!ym_val["warnings"].as_array().unwrap().is_empty());
        assert!(String::from_utf8_lossy(&out_check_ym.stderr).contains("199901"));

        // 2. query --check-freshness with unlisted period emits warning
        {
            let mut q = queue.lock().unwrap();
            q.push_back(read_fixture("ftc/flat/02_appnGroupSttusList.xml"));
        }
        let out_fresh = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "199905",
                "--check-freshness",
            ],
            &envs,
        );
        assert!(out_fresh.status.success());
        let fresh_val: Value = serde_json::from_slice(&out_fresh.stdout).unwrap();
        assert!(!fresh_val["warnings"].as_array().unwrap().is_empty());

        // 3. totalCount mismatch across pages -> Exit != 0, stdout empty
        {
            let mut q = queue.lock().unwrap();
            q.clear();
            q.push_back(read_fixture("ftc/edge/page_1_of_2.xml"));
            q.push_back(read_fixture("ftc/edge/page_2_total_count_mismatch.xml"));
        }
        let out_mismatch = run_cli(
            ws.path(),
            &[
                "query",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
                "--all-pages",
            ],
            &envs,
        );
        assert!(!out_mismatch.status.success());
        assert!(out_mismatch.stdout.is_empty());

        // 4. duplicate items across pages -> Exit != 0, stdout empty
        {
            let mut q = queue.lock().unwrap();
            q.clear();
            q.push_back(read_fixture("ftc/edge/page_1_of_2.xml"));
            q.push_back(read_fixture("ftc/edge/page_2_duplicate_items.xml"));
        }
        let out_dup = run_cli(
            ws.path(),
            &[
                "query",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
                "--all-pages",
            ],
            &envs,
        );
        assert!(!out_dup.status.success());
        assert!(out_dup.stdout.is_empty());
    }

    #[test]
    fn cli_e2e_opendart_fallback_key_and_corp_name_filter() {
        let ws = TempDir::new().expect("tempdir");
        let fallback_key = "SYNTHETIC_DART_FALLBACK_KEY_000000000001";

        let mock = MockServer::start(|req| match req.path.as_str() {
            "/corpCode.xml" => MockResponse::zip(read_fixture("dart/corp_code_valid.zip")),
            _ => MockResponse {
                status: 404,
                headers: vec![],
                body: Vec::new(),
            },
        });

        let out = run_cli(
            ws.path(),
            &[
                "lookup-dart",
                "corp-code",
                "--corp-name",
                "합성알파",
                "--format",
                "csv",
            ],
            &[
                ("OPENDART_API_KEY", fallback_key),
                ("EGROUP_TEST_OPENDART_BASE_URL", mock.base_url.as_str()),
            ],
        );
        assert!(out.status.success());
        assert_zero_secret_leaks(&out, &[fallback_key]);
        let mut rdr = csv::Reader::from_reader(out.stdout.as_slice());
        let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(&rows[0][0], "00000001");
    }

    #[test]
    fn cli_e2e_all_pages_before_positional_operation_and_false_mode() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let queue_clone = Arc::clone(&queue);

        let mock = MockServer::start(move |req| {
            if req.path == "/publicYmList/publicYmListApi" {
                return MockResponse::xml(read_fixture("ftc/flat/01_publicYmList.xml"));
            }
            let body = queue_clone
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| read_fixture("ftc/edge/page_2_of_2.xml"));
            MockResponse::xml(body)
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. --all-pages placed BEFORE positional <OPERATION>
        {
            let mut q = queue.lock().unwrap();
            q.clear();
            q.push_back(read_fixture("ftc/edge/page_1_of_2.xml"));
            q.push_back(read_fixture("ftc/edge/page_2_of_2.xml"));
        }
        let out_before = run_cli(
            ws.path(),
            &[
                "query",
                "--all-pages",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
            ],
            &envs,
        );
        assert!(
            out_before.status.success(),
            "query --all-pages <OP> failed: {}",
            String::from_utf8_lossy(&out_before.stderr)
        );
        let val_before: Value = serde_json::from_slice(&out_before.stdout).unwrap();
        assert_eq!(val_before["items"].as_array().unwrap().len(), 3);
        assert_eq!(val_before["pages_fetched"], 2);
        assert_eq!(mock.recorded().len(), 2);

        // 2. --all-pages=true placed BEFORE positional <OPERATION>
        {
            let mut q = queue.lock().unwrap();
            q.clear();
            q.push_back(read_fixture("ftc/edge/page_1_of_2.xml"));
            q.push_back(read_fixture("ftc/edge/page_2_of_2.xml"));
        }
        let before_true = mock.recorded().len();
        let out_true = run_cli(
            ws.path(),
            &[
                "query",
                "--all-pages=true",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
            ],
            &envs,
        );
        assert!(out_true.status.success());
        let val_true: Value = serde_json::from_slice(&out_true.stdout).unwrap();
        assert_eq!(val_true["items"].as_array().unwrap().len(), 3);
        assert_eq!(val_true["pages_fetched"], 2);
        assert_eq!(mock.recorded().len() - before_true, 2);

        // 3. --all-pages=false fetches only a single page
        {
            let mut q = queue.lock().unwrap();
            q.clear();
            q.push_back(read_fixture("ftc/edge/page_1_of_2.xml"));
            q.push_back(read_fixture("ftc/edge/page_2_of_2.xml"));
        }
        let before_false = mock.recorded().len();
        let out_false = run_cli(
            ws.path(),
            &[
                "query",
                "--all-pages=false",
                "affiliationCompSttusListApi",
                "--presentn-year",
                "202505",
                "--num-of-rows",
                "2",
            ],
            &envs,
        );
        assert!(out_false.status.success());
        let val_false: Value = serde_json::from_slice(&out_false.stdout).unwrap();
        assert_eq!(val_false["items"].as_array().unwrap().len(), 2);
        assert_eq!(val_false["pages_fetched"], 1);
        assert_eq!(mock.recorded().len() - before_false, 1);

        // 4. public-ym --all-pages and --all-pages=false
        let out_ym_all = run_cli(ws.path(), &["public-ym", "--all-pages"], &envs);
        assert!(out_ym_all.status.success());
        let out_ym_false = run_cli(ws.path(), &["public-ym", "--all-pages=false"], &envs);
        assert!(out_ym_false.status.success());
        let ym_false_val: Value = serde_json::from_slice(&out_ym_false.stdout).unwrap();
        assert_eq!(ym_false_val["pages_fetched"], 1);
    }

    #[test]
    fn cli_e2e_cache_dir_existing_regular_file_fails_preflight_zero_requests() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";
        std::fs::write(ws.path().join("regular_file.txt"), b"not a directory").unwrap();

        let mock = MockServer::start(|_| {
            MockResponse::xml(read_fixture("ftc/flat/02_appnGroupSttusList.xml"))
        });

        let envs = [
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        // 1. query --cache-dir <existing_regular_file>
        let out_query = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--cache-dir",
                "regular_file.txt",
            ],
            &envs,
        );
        assert!(!out_query.status.success());
        assert!(out_query.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_query.stderr).contains("not a directory"));
        assert_eq!(mock.recorded().len(), 0);

        // 2. EGROUP_CACHE_DIR=<existing_regular_file>
        let out_env = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
            ],
            &[
                ("EGROUP_API_KEY", dummy_key),
                ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
                ("EGROUP_CACHE_DIR", "regular_file.txt"),
            ],
        );
        assert!(!out_env.status.success());
        assert!(out_env.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_env.stderr).contains("not a directory"));
        assert_eq!(mock.recorded().len(), 0);

        // 3. public-ym --cache-dir <existing_regular_file>
        let out_ym = run_cli(
            ws.path(),
            &["public-ym", "--cache-dir", "regular_file.txt"],
            &envs,
        );
        assert!(!out_ym.status.success());
        assert!(out_ym.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_ym.stderr).contains("not a directory"));
        assert_eq!(mock.recorded().len(), 0);
    }

    #[test]
    fn cli_e2e_15091902_check_freshness_deduplicates_cutoff_warning() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let mock = MockServer::start(|req| match req.path.as_str() {
            "/publicYmList/publicYmListApi" => {
                MockResponse::xml(read_fixture("ftc/flat/01_publicYmList.xml"))
            }
            "/typeOfBusinessCompSttusList/typeOfBusinessCompSttusListApi" => {
                MockResponse::xml(read_fixture("ftc/errors/15091902_post_202305_empty.xml"))
            }
            _ => MockResponse::xml(read_fixture("ftc/errors/empty_normal_totalCount_0.xml")),
        });

        let out = run_cli(
            ws.path(),
            &[
                "query",
                "typeOfBusinessCompSttusListApi",
                "--presentn-year",
                "202405",
                "--check-freshness",
            ],
            &[
                ("EGROUP_API_KEY", dummy_key),
                ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
            ],
        );
        assert!(out.status.success());
        let val: Value = serde_json::from_slice(&out.stdout).unwrap();
        let warnings = val["warnings"].as_array().unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "expected exactly 1 deduplicated cutoff warning, got: {warnings:?}"
        );
        assert!(warnings[0].as_str().unwrap().contains("202305"));
    }
}
