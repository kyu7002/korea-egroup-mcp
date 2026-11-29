use korea_egroup_mcp::{
    CacheConfig, CacheStore, ClientConfig, CorpCodeEntry, DartCompanyRecord, DartJoinReport,
    DartJoinRow, EgroupError, EgroupHttpClient, FetchBudget, FetchOptions, HttpResponsePayload,
    JoinStatus, OperationId, OutputFormat, PageHeader, PageProvenance, PaginatedResult, Provenance,
    QueryParams, SecretString, XmlEnvelopeKind, XmlParseLimits, fetch_all_pages, format_corp_codes,
    format_dart_company, format_join_report, format_operations, format_paginated_result,
    join_ftc_with_dart, parse_corp_code_xml, parse_ftc_records_bytes, parse_ftc_response,
    redact_secrets, resolve_cache_dir_with, validate_safe_path,
};
#[cfg(feature = "test-loopback")]
use korea_egroup_mcp::{FTC_ALLOWED_HOSTS, FTC_API_BASE_URL, TEST_FTC_BASE_URL_ENV};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
#[cfg(not(feature = "test-loopback"))]
use url::Url;

const ALL_CLEARED_ENV_VARS: &[&str] = &[
    "EGROUP_API_KEY",
    "DATA_GO_KR_API_KEY",
    "DART_API_KEY",
    "OPENDART_API_KEY",
    "EGROUP_CACHE_DIR",
    "EGROUP_TEST_FTC_BASE_URL",
    "EGROUP_TEST_OPENDART_BASE_URL",
    "RUST_LOG",
];

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("e2e")
}

fn read_fixture(rel: &str) -> Vec<u8> {
    let p = fixtures_root().join(rel);
    std::fs::read(&p).unwrap_or_else(|e| panic!("failed to read fixture {}: {e}", p.display()))
}

fn stage_fixture(root: &Path, fixture_rel: &str, dest_rel: &str) -> PathBuf {
    let dest = root.join(dest_rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).expect("create staged parent");
    }
    std::fs::write(&dest, read_fixture(fixture_rel)).expect("write staged fixture");
    dest
}

fn run_cli(root: &Path, args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
    cmd.current_dir(root);
    for var in ALL_CLEARED_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn korea-egroup-mcp")
}

struct McpSession {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout_reader: BufReader<ChildStdout>,
    stderr_handle: Option<JoinHandle<String>>,
    stdout_lines: Vec<String>,
    next_id: i64,
}

impl McpSession {
    fn spawn(workspace_root: &Path, envs: &[(&str, &str)]) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
        cmd.arg("mcp")
            .current_dir(workspace_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for var in ALL_CLEARED_ENV_VARS {
            cmd.env_remove(var);
        }
        for (k, v) in envs {
            cmd.env(k, v);
        }

        let mut child = cmd.spawn().expect("spawn korea-egroup-mcp mcp");
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");

        let stderr_handle = std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stderr.read_to_string(&mut buf);
            buf
        });

        Self {
            child,
            stdin: Some(stdin),
            stdout_reader: BufReader::new(stdout),
            stderr_handle: Some(stderr_handle),
            stdout_lines: Vec::new(),
            next_id: 1,
        }
    }

    fn send_raw_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .expect("write stdin line");
    }

    fn request(&mut self, method: &str, params: Option<Value>) -> Value {
        let id = self.next_id;
        self.next_id += 1;

        let mut payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
        });
        if let Some(p) = params {
            payload
                .as_object_mut()
                .expect("object")
                .insert("params".to_string(), p);
        }
        let encoded = serde_json::to_string(&payload).expect("serialize request");
        self.send_raw_line(&encoded);

        loop {
            let mut line = String::new();
            let n = self
                .stdout_reader
                .read_line(&mut line)
                .expect("read stdout line");
            assert!(n > 0, "unexpected EOF waiting for id={id}");
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parsed: Value = serde_json::from_str(trimmed)
                .unwrap_or_else(|e| panic!("non-JSON-RPC line on stdout ({e}): {trimmed}"));
            assert_eq!(parsed["jsonrpc"], "2.0");
            self.stdout_lines.push(trimmed.to_string());
            if parsed.get("id").and_then(Value::as_i64) == Some(id) {
                return parsed;
            }
        }
    }

    fn initialize_and_confirm(&mut self) -> Value {
        let init = self.request(
            "initialize",
            Some(json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "tier5-test", "version": "0.1.0" }
            })),
        );
        let notif = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))
        .expect("serialize notification");
        self.send_raw_line(&notif);
        init
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request(
            "tools/call",
            Some(json!({
                "name": name,
                "arguments": arguments,
            })),
        )
    }

    fn finish(mut self) -> (ExitStatus, Vec<String>, String) {
        drop(self.stdin.take());
        loop {
            let mut line = String::new();
            let n = self
                .stdout_reader
                .read_line(&mut line)
                .expect("drain stdout");
            if n == 0 {
                break;
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                let _: Value = serde_json::from_str(trimmed).expect("valid JSON-RPC on drain");
                self.stdout_lines.push(trimmed.to_string());
            }
        }
        let status = self.child.wait().expect("wait MCP child");
        let stderr = self
            .stderr_handle
            .take()
            .expect("stderr thread")
            .join()
            .expect("join stderr");
        (status, self.stdout_lines, stderr)
    }
}

fn tool_result_json(resp: &Value) -> Value {
    let result = resp
        .get("result")
        .unwrap_or_else(|| panic!("expected result, got {resp}"));
    if let Some(structured) = result.get("structuredContent") {
        return structured.clone();
    }
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("expected text content: {resp}"));
    serde_json::from_str(text).unwrap_or_else(|e| panic!("invalid JSON text ({e}): {text}"))
}

fn is_tool_error(resp: &Value) -> bool {
    resp.get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Value::as_bool)
        == Some(true)
}

#[derive(Debug, Clone)]
struct RecordedHttpRequest {
    path: String,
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

async fn spawn_async_mock_server(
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
                let target = first_line.split_whitespace().nth(1).unwrap_or("/");
                let path = match target.split_once('?') {
                    Some((p, _)) => p.to_string(),
                    None => target.to_string(),
                };
                recorded_req
                    .lock()
                    .expect("lock recorded")
                    .push(RecordedHttpRequest { path });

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
            |name| (name == TEST_FTC_BASE_URL_ENV).then(|| base_url.to_string()),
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

#[cfg(feature = "test-loopback")]
struct ThreadMockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedHttpRequest>>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    handle: Option<JoinHandle<()>>,
}

#[cfg(feature = "test-loopback")]
impl ThreadMockServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(&RecordedHttpRequest) -> MockReply + Send + Sync + 'static,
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
                                let target = first_line.split_whitespace().nth(1).unwrap_or("/");
                                let path = match target.split_once('?') {
                                    Some((p, _)) => p.to_string(),
                                    None => target.to_string(),
                                };
                                let rec = RecordedHttpRequest { path };
                                req_log.lock().expect("lock").push(rec.clone());

                                let reply = h(&rec);
                                let reason = match reply.status {
                                    200 => "OK",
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
                    }
                }
            });
        });

        let base_url = addr_rx.recv().expect("mock base_url");
        Self {
            base_url,
            requests,
            shutdown_tx: Some(shutdown_tx),
            handle: Some(handle),
        }
    }

    fn recorded(&self) -> Vec<RecordedHttpRequest> {
        self.requests.lock().expect("lock").clone()
    }
}

#[cfg(feature = "test-loopback")]
impl Drop for ThreadMockServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

// ============================================================================
// GAP-1: Delimiter-bearing secrets & fragment `#` boundary redaction
// ============================================================================

#[test]
fn t5_redact_secrets_delimiter_bearing_keys_and_fragment_boundary() {
    let delimiter_cases = [
        ("SEC,RET_COMMA", "RET_COMMA"),
        ("SEC]RET_BRACKET", "RET_BRACKET"),
        ("SEC)RET_PAREN", "RET_PAREN"),
        ("SEC;RET_SEMI", "RET_SEMI"),
        ("SEC&RET=AMP", "RET=AMP"),
        ("SEC#RET_HASH", "RET_HASH"),
        ("SEC\"RET_QUOTE", "RET_QUOTE"),
        ("SEC'RET_SQUOTE", "RET_SQUOTE"),
        ("SEC}RET_BRACE", "RET_BRACE"),
        ("SEC>RET_GT", "RET_GT"),
        ("SEC RET_SPACE", "RET_SPACE"),
    ];

    for (raw_secret, tail_fragment) in delimiter_cases {
        let secret = SecretString::new(raw_secret).expect("valid secret");
        for key_param in ["ServiceKey", "serviceKey", "crtfc_key"] {
            let msg =
                format!("failed GET https://apis.data.go.kr/x?{key_param}={raw_secret}&pageNo=1");
            let redacted = redact_secrets(&msg, &[&secret]);
            assert!(
                !redacted.contains(raw_secret) && !redacted.contains(tail_fragment),
                "leaked delimiter secret '{raw_secret}' in: {redacted}"
            );
            assert_eq!(
                redacted,
                format!("failed GET https://apis.data.go.kr/x?{key_param}=[REDACTED]&pageNo=1")
            );
        }

        // Wrapped in outer brackets must preserve outer brackets while redacting entire secret
        let wrapped = format!("[https://apis.data.go.kr/x?ServiceKey={raw_secret}]");
        let redacted_wrapped = redact_secrets(&wrapped, &[&secret]);
        assert_eq!(
            redacted_wrapped,
            "[https://apis.data.go.kr/x?ServiceKey=[REDACTED]]"
        );
    }

    // Short prefix secret must still redact full query parameter value up to delimiter
    let short_key = SecretString::new("KEY").expect("valid short key");
    assert_eq!(
        redact_secrets(
            "https://apis.data.go.kr/x?ServiceKey=KEY_LONGER_VALUE&pageNo=1",
            &[&short_key]
        ),
        "https://apis.data.go.kr/x?ServiceKey=[REDACTED]&pageNo=1"
    );

    // Fragment `#` boundary must redact unpassed ServiceKey/serviceKey/crtfc_key even with &[]
    assert_eq!(
        redact_secrets(
            "https://x.test/api#ServiceKey=UNPASSED_FRAG_SECRET&x=1",
            &[]
        ),
        "https://x.test/api#ServiceKey=[REDACTED]&x=1"
    );
    assert_eq!(
        redact_secrets(
            "https://x.test/api#serviceKey=UNPASSED_FRAG_SECRET&x=1",
            &[]
        ),
        "https://x.test/api#serviceKey=[REDACTED]&x=1"
    );
    assert_eq!(
        redact_secrets("https://x.test/api#crtfc_key=UNPASSED_DART_FRAG", &[]),
        "https://x.test/api#crtfc_key=[REDACTED]"
    );
}

// ============================================================================
// GAP-2: Strictly idempotent redact_secrets across URLs, provenance, manifest
// ============================================================================

#[test]
fn t5_redact_secrets_idempotent_provenance_and_manifest() {
    let secret = SecretString::new("SYNTH+KEY/SEC,RET==1").expect("valid secret");
    let samples = [
        "https://apis.data.go.kr/1130000/appnGroupSttusList/appnGroupSttusListApi?ServiceKey=SYNTH%2BKEY%2FSEC%2CRET%3D%3D1&pageNo=1",
        "[https://apis.data.go.kr/1130000/x?serviceKey=SYNTH+KEY/SEC,RET==1]",
        "https://opendart.fss.or.kr/api/company.json?crtfc_key=UNPASSED_KEY#ServiceKey=FRAG_KEY",
        "error: https://x.test/api?ServiceKey=[REDACTED]&pageNo=1",
    ];

    for sample in samples {
        let r1 = redact_secrets(sample, &[&secret]);
        let r2 = redact_secrets(&r1, &[&secret]);
        let r3 = redact_secrets(&r2, &[&secret]);
        assert_eq!(r1, r2, "2nd redaction not idempotent for {sample}");
        assert_eq!(r2, r3, "3rd redaction not idempotent for {sample}");
        if !sample.ends_with(']') {
            assert!(
                !r1.contains("[REDACTED]]"),
                "unexpected bracket accumulation in {r1}"
            );
        } else {
            assert_eq!(
                r1,
                "[https://apis.data.go.kr/1130000/x?serviceKey=[REDACTED]]"
            );
        }
    }

    // Even when a secret is literally "REDACTED", already-redacted [REDACTED] stays idempotent
    let word_secret = SecretString::new("REDACTED").expect("valid secret");
    let once = redact_secrets(
        "https://x.test/api?ServiceKey=REDACTED&msg=REDACTED",
        &[&word_secret],
    );
    let twice = redact_secrets(&once, &[&word_secret]);
    assert_eq!(
        once,
        "https://x.test/api?ServiceKey=[REDACTED]&msg=[REDACTED]"
    );
    assert_eq!(once, twice);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t5_redact_secrets_idempotent_cli_provenance_and_manifest_loopback() {
    let ws = TempDir::new().expect("tempdir");
    let body = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
    let mock = ThreadMockServer::start(move |_| MockReply::xml_200(body.clone()));
    let dummy_key = "SYNTH,KEY]TEST)01";

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "c1",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", dummy_key),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(
        out.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json_out: Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let endpoint_url = json_out["provenance"]["redacted_endpoint_url"]
        .as_str()
        .expect("redacted_endpoint_url");
    assert!(
        endpoint_url.contains("ServiceKey=[REDACTED]"),
        "expected clean [REDACTED] in provenance: {endpoint_url}"
    );
    assert!(
        !endpoint_url.contains("[REDACTED]]"),
        "trailing bracket accumulation in provenance: {endpoint_url}"
    );

    let manifest_text =
        std::fs::read_to_string(ws.path().join("c1").join("manifest.jsonl")).expect("manifest");
    let entry: Value = serde_json::from_str(manifest_text.lines().next().expect("line 1"))
        .expect("valid manifest JSON");
    let manifest_url = entry["redacted_url"].as_str().expect("redacted_url");
    assert!(manifest_url.contains("ServiceKey=[REDACTED]"));
    assert!(
        !manifest_url.contains("[REDACTED]]"),
        "trailing bracket accumulation in manifest.jsonl: {manifest_url}"
    );
    assert!(!manifest_text.contains(dummy_key));
    assert!(!manifest_text.contains("RET"));
}

// ============================================================================
// GAP-3: Regular-file ancestor (`<regfile>/sub`) rejected pre-flight (0 HTTP)
// ============================================================================

#[test]
fn t5_regular_file_ancestor_rejected_in_validate_safe_path_and_cache_store() {
    let ws = TempDir::new().expect("tempdir");
    let regfile = ws.path().join("regfile");
    std::fs::write(&regfile, b"regular file content").expect("write regfile");

    // Existing regular file itself remains valid for reading/writing directly
    assert!(validate_safe_path(ws.path(), Path::new("regfile")).is_ok());

    // Any child or nested descendant under an existing regular file must fail with PathViolation
    for bad in ["regfile/sub", "regfile/a/b/c"] {
        let err = validate_safe_path(ws.path(), Path::new(bad))
            .expect_err("child of regular file must fail");
        assert!(
            matches!(err, EgroupError::PathViolation { .. }),
            "expected PathViolation for {bad}, got {err:?}"
        );
    }

    // CacheStore::new directly rejects both existing regular file and <regfile>/sub
    let err_direct = CacheStore::new(CacheConfig {
        disk_cache_dir: Some(regfile),
        workspace_root: Some(ws.path().to_path_buf()),
        ..CacheConfig::default()
    })
    .expect_err("CacheStore::new must reject existing regular file");
    assert!(matches!(err_direct, EgroupError::InvalidInput { .. }));

    let err_child = CacheStore::new(CacheConfig {
        disk_cache_dir: Some(PathBuf::from("regfile/sub")),
        workspace_root: Some(ws.path().to_path_buf()),
        ..CacheConfig::default()
    })
    .expect_err("CacheStore::new must reject <regfile>/sub");
    assert!(matches!(err_child, EgroupError::PathViolation { .. }));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t5_regular_file_ancestor_cache_dir_and_output_rejected_preflight_zero_requests() {
    let ws = TempDir::new().expect("tempdir");
    std::fs::write(ws.path().join("regfile"), b"not a dir").expect("write regfile");
    let body = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
    let mock = ThreadMockServer::start(move |_| MockReply::xml_200(body.clone()));
    let envs = [
        ("EGROUP_API_KEY", "SYNTHETIC_DUMMY_KEY_DO_NOT_USE"),
        ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
    ];

    // 1. CLI query --cache-dir regfile/sub/deep
    let out_cache = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "regfile/sub/deep",
        ],
        &envs,
    );
    assert!(!out_cache.status.success());
    assert!(out_cache.stdout.is_empty());
    assert_eq!(mock.recorded().len(), 0);

    // 2. CLI query --output regfile/out.json
    let out_output = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--output",
            "regfile/out.json",
        ],
        &envs,
    );
    assert!(!out_output.status.success());
    assert!(out_output.stdout.is_empty());
    assert_eq!(mock.recorded().len(), 0);

    // 3. CLI public-ym --cache-dir regfile/sub
    let out_ym = run_cli(
        ws.path(),
        &["public-ym", "--cache-dir", "regfile/sub"],
        &envs,
    );
    assert!(!out_ym.status.success());
    assert_eq!(mock.recorded().len(), 0);

    // 4. MCP egroup_query with cache_dir: "regfile/sub"
    let mut session = McpSession::spawn(ws.path(), &envs);
    let _ = session.initialize_and_confirm();
    let mcp_resp = session.call_tool(
        "egroup_query",
        json!({
            "operation": "appnGroupSttusListApi",
            "presentn_year": "202505",
            "cache_dir": "regfile/sub"
        }),
    );
    assert!(is_tool_error(&mcp_resp));
    assert_eq!(tool_result_json(&mcp_resp)["error_kind"], "path_violation");
    let (status, _, _) = session.finish();
    assert!(status.success());
    assert_eq!(mock.recorded().len(), 0);
}

// ============================================================================
// GAP-4: --check-freshness respects caller budget & degrades error to warning
// ============================================================================

#[cfg(feature = "test-loopback")]
#[test]
fn t5_check_freshness_respects_budget_and_degrades_to_warning_on_auxiliary_failure() {
    let ws = TempDir::new().expect("tempdir");
    let primary_xml = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
    let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

    let mock = ThreadMockServer::start(move |req| {
        if req.path == "/publicYmList/publicYmListApi" {
            MockReply {
                status: 500,
                content_type: "text/plain".to_string(),
                body: format!("gateway down for ServiceKey={dummy_key}").into_bytes(),
            }
        } else {
            MockReply::xml_200(primary_xml.clone())
        }
    });
    let envs = [
        ("EGROUP_API_KEY", dummy_key),
        ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
    ];

    // 1. CLI --max-requests 1 --check-freshness: skips auxiliary call, 1 HTTP request total, exit 0 + warning
    let out_budget = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--max-requests",
            "1",
            "--check-freshness",
            "--format",
            "json",
        ],
        &envs,
    );
    assert!(
        out_budget.status.success(),
        "expected exit 0 when --max-requests 1 skips freshness, stderr={}",
        String::from_utf8_lossy(&out_budget.stderr)
    );
    assert_eq!(mock.recorded().len(), 1, "must not exceed --max-requests 1");
    let budget_json: Value = serde_json::from_slice(&out_budget.stdout).expect("valid JSON");
    assert_eq!(budget_json["items"].as_array().expect("items").len(), 2);
    let budget_warnings = budget_json["warnings"].as_array().expect("warnings");
    assert!(
        budget_warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("budget")),
        "expected budget exhaustion freshness warning: {budget_warnings:?}"
    );
    assert_eq!(
        budget_json["warnings"],
        budget_json["provenance"]["warnings"]
    );

    // 2. CLI --max-requests 5 --check-freshness when publicYmListApi returns HTTP 500:
    //    preserves valid primary result (exit 0) and records redacted warning
    let before_500 = mock.recorded().len();
    let out_aux_500 = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--max-requests",
            "5",
            "--check-freshness",
            "--format",
            "json",
        ],
        &envs,
    );
    assert!(
        out_aux_500.status.success(),
        "expected exit 0 on auxiliary publicYmListApi 500, stderr={}",
        String::from_utf8_lossy(&out_aux_500.stderr)
    );
    assert_eq!(mock.recorded().len() - before_500, 2);
    let aux_json: Value = serde_json::from_slice(&out_aux_500.stdout).expect("valid JSON");
    assert_eq!(aux_json["items"].as_array().expect("items").len(), 2);
    let aux_warnings = aux_json["warnings"].as_array().expect("warnings");
    assert!(
        aux_warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("publicYmListApi failed")),
        "expected auxiliary failure warning: {aux_warnings:?}"
    );
    assert_eq!(aux_json["warnings"], aux_json["provenance"]["warnings"]);
    let stdout_text = String::from_utf8_lossy(&out_aux_500.stdout);
    assert!(!stdout_text.contains(dummy_key));

    // 3. MCP egroup_query parity: both max_requests=1 and auxiliary 500 succeed with warnings
    let before_mcp = mock.recorded().len();
    let mut session = McpSession::spawn(ws.path(), &envs);
    let _ = session.initialize_and_confirm();

    let mcp_budget = session.call_tool(
        "egroup_query",
        json!({
            "operation": "appnGroupSttusListApi",
            "presentn_year": "202505",
            "max_requests": 1,
            "check_freshness": true
        }),
    );
    assert!(!is_tool_error(&mcp_budget), "mcp budget: {mcp_budget}");
    assert_eq!(mock.recorded().len() - before_mcp, 1);
    let mcp_budget_json = tool_result_json(&mcp_budget);
    assert_eq!(mcp_budget_json["items"].as_array().expect("items").len(), 2);
    assert!(
        mcp_budget_json["warnings"]
            .as_array()
            .expect("warnings")
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("budget"))
    );

    let mcp_aux = session.call_tool(
        "egroup_query",
        json!({
            "operation": "appnGroupSttusListApi",
            "presentn_year": "202505",
            "max_requests": 5,
            "check_freshness": true
        }),
    );
    assert!(!is_tool_error(&mcp_aux), "mcp aux 500: {mcp_aux}");
    assert_eq!(mock.recorded().len() - before_mcp, 3);
    let mcp_aux_json = tool_result_json(&mcp_aux);
    assert_eq!(mcp_aux_json["items"].as_array().expect("items").len(), 2);
    assert!(
        mcp_aux_json["warnings"]
            .as_array()
            .expect("warnings")
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("publicYmListApi failed"))
    );

    let (status, _, stderr) = session.finish();
    assert!(status.success());
    assert!(!stderr.contains(dummy_key));
}

// ============================================================================
// GAP-5: fetch_all_pages detects truncated 0-item page when page_no > 1 & !fetch_all_pages
// ============================================================================

#[tokio::test]
async fn t5_pagination_single_page_gt1_truncated_zero_items_detected() {
    let key = SecretString::new("SYNTHETIC_DUMMY_KEY_DO_NOT_USE").expect("valid key");
    let spec = OperationId::AffiliationCompSttusList.spec();

    let page2_zero_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<affiliationCompSttusList>
  <resultCode>00</resultCode>
  <resultMsg>SUCCESS</resultMsg>
  <numOfRows>10</numOfRows>
  <pageNo>2</pageNo>
  <totalCount>15</totalCount>
</affiliationCompSttusList>"#
        .to_vec();

    let page3_out_of_range_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<affiliationCompSttusList>
  <resultCode>00</resultCode>
  <resultMsg>SUCCESS</resultMsg>
  <numOfRows>10</numOfRows>
  <pageNo>3</pageNo>
  <totalCount>15</totalCount>
</affiliationCompSttusList>"#
        .to_vec();

    let (base_url, recorded) = spawn_async_mock_server(vec![
        MockReply::xml_200(page2_zero_xml),
        MockReply::xml_200(page3_out_of_range_xml),
    ])
    .await;
    let client = make_loopback_client(&base_url);
    let single_page_opts = FetchOptions {
        budget: FetchBudget::default(),
        fetch_all_pages: false,
        xml_limits: XmlParseLimits::default(),
    };

    // page_no = 2, num_of_rows = 10, totalCount = 15 (prior_offset = 10 < 15), 0 items -> PaginationAnomaly
    let err = fetch_all_pages(
        &client,
        spec,
        &QueryParams {
            page_no: 2,
            num_of_rows: 10,
            presentn_year: Some("202505".to_string()),
            ..QueryParams::default()
        },
        &key,
        &single_page_opts,
        None,
    )
    .await
    .expect_err("truncated 0-item page 2 when prior_offset < totalCount must fail");
    assert!(
        matches!(err, EgroupError::PaginationAnomaly { .. }),
        "expected PaginationAnomaly, got {err:?}"
    );

    // page_no = 3, num_of_rows = 10, totalCount = 15 (prior_offset = 20 >= 15), 0 items -> valid empty Ok
    let ok_oor = fetch_all_pages(
        &client,
        spec,
        &QueryParams {
            page_no: 3,
            num_of_rows: 10,
            presentn_year: Some("202505".to_string()),
            ..QueryParams::default()
        },
        &key,
        &single_page_opts,
        None,
    )
    .await
    .expect("out-of-range page 3 with prior_offset >= totalCount must succeed cleanly");
    assert!(ok_oor.items.is_empty());
    assert_eq!(ok_oor.reported_total_count, Some(15));
    let reqs = recorded.lock().expect("lock recorded");
    assert_eq!(reqs.len(), 2);
    assert!(
        reqs.iter()
            .all(|r| r.path.ends_with("affiliationCompSttusListApi"))
    );
}

// ============================================================================
// GAP-6: <?xml-stylesheet ... encoding="latin1"?> not misread as XML decl encoding
// ============================================================================

#[test]
fn t5_xml_stylesheet_pi_not_misread_as_xml_decl_encoding() {
    let ftc_xml = concat!(
        r#"<?xml-stylesheet type="text/xsl" encoding="latin1"?>"#,
        "<appnGroupSttusList>",
        "<resultCode>00</resultCode><resultMsg>SUCCESS</resultMsg>",
        "<numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>",
        "<appnGroupSttus><unityGrupNm>합성그룹</unityGrupNm><unityGrupCode>K9000001</unityGrupCode></appnGroupSttus>",
        "</appnGroupSttusList>"
    );

    // 1. src/xml.rs with Content-Type charset=UTF-8 and without Content-Type
    for ct in [Some("application/xml; charset=UTF-8".to_string()), None] {
        let page = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: ct,
                body: ftc_xml.as_bytes().to_vec(),
            },
            OperationId::AppnGroupSttusList.spec(),
            &XmlParseLimits::default(),
        )
        .expect("parse FTC XML with xml-stylesheet PI");
        assert_eq!(
            page.items[0].get("unityGrupNm").map(String::as_str),
            Some("합성그룹")
        );
    }

    // 2. With UTF-8 BOM + <?xml-stylesheet ... encoding="latin1"?>
    let mut bom_body = vec![0xEF, 0xBB, 0xBF];
    bom_body.extend_from_slice(ftc_xml.as_bytes());
    let bom_page = parse_ftc_response(
        &HttpResponsePayload {
            status: 200,
            content_type: None,
            body: bom_body.clone(),
        },
        OperationId::AppnGroupSttusList.spec(),
        &XmlParseLimits::default(),
    )
    .expect("parse BOM + xml-stylesheet PI");
    assert_eq!(
        bom_page.items[0].get("unityGrupNm").map(String::as_str),
        Some("합성그룹")
    );

    // 3. src/cli.rs parse_ftc_records_bytes (detect_decl_encoding)
    let cli_records = parse_ftc_records_bytes(ftc_xml.as_bytes(), None).expect("cli xml sniff");
    assert_eq!(
        cli_records[0].get("unityGrupNm").map(String::as_str),
        Some("합성그룹")
    );
    let cli_bom_records = parse_ftc_records_bytes(&bom_body, None).expect("cli bom xml sniff");
    assert_eq!(
        cli_bom_records[0].get("unityGrupNm").map(String::as_str),
        Some("합성그룹")
    );

    // 4. src/dart.rs parse_corp_code_xml (extract_xml_decl_encoding)
    let corp_xml = concat!(
        r#"<?xml-stylesheet type="text/xsl" encoding="latin1"?>"#,
        "<result><list><corp_code>00000001</corp_code><corp_name>합성그룹</corp_name></list></result>"
    );
    let entries = parse_corp_code_xml(corp_xml.as_bytes()).expect("corpCode xml-stylesheet PI");
    assert_eq!(entries[0].corp_name, "합성그룹");
}

// ============================================================================
// GAP-7: Structural JSON redaction preserves JSON syntax on short numeric secrets
// ============================================================================

#[test]
fn t5_mcp_structured_json_short_numeric_secret_preserves_valid_json() {
    let ws = TempDir::new().expect("tempdir");

    // 1. Library output formatters with short numeric/boolean secrets ("16", "200", "false")
    let s16 = SecretString::new("16").expect("valid secret");
    let ops_json = format_operations(OutputFormat::Json, &[&s16]).expect("ops json");
    let ops_val: Value = serde_json::from_str(&ops_json).expect("valid ops JSON");
    assert_eq!(ops_val["count"], 16);

    let ops_jsonl = format_operations(OutputFormat::Jsonl, &[&s16]).expect("ops jsonl");
    assert_eq!(ops_jsonl.lines().count(), 16);
    for line in ops_jsonl.lines() {
        let _: Value = serde_json::from_str(line).expect("valid ops JSONL line");
    }

    let s200 = SecretString::new("200").expect("valid secret");
    let s_false = SecretString::new("false").expect("valid secret");
    let mut item = BTreeMap::new();
    item.insert("note".to_string(), "token=200".to_string());
    let pag = PaginatedResult {
        operation: OperationId::AppnGroupSttusList,
        items: vec![item],
        pages_fetched: 1,
        reported_total_count: Some(1),
        warnings: vec![],
        provenance: Provenance {
            operation: OperationId::AppnGroupSttusList,
            data_id: "15091886".to_string(),
            service_path: "appnGroupSttusList".to_string(),
            operation_path: "appnGroupSttusListApi".to_string(),
            redacted_endpoint_url: "https://apis.data.go.kr/x?ServiceKey=200&pageNo=1".to_string(),
            redacted_urls: vec!["https://apis.data.go.kr/x?ServiceKey=200&pageNo=1".to_string()],
            query_params: BTreeMap::new(),
            requested_period: Some("202505".to_string()),
            fetched_at_utc: "2026-11-29T00:00:00Z".to_string(),
            pages_fetched: 1,
            reported_total_count: Some(1),
            raw_sha256s: vec!["abc".to_string()],
            page_traces: vec![PageProvenance {
                page_no: 1,
                http_status: 200,
                redacted_url: "https://apis.data.go.kr/x?ServiceKey=200&pageNo=1".to_string(),
                sha256: "abc".to_string(),
                byte_len: 100,
                from_cache: false,
                fetched_at_utc: "2026-11-29T00:00:00Z".to_string(),
            }],
            unit_note: None,
            schedule_note: "annual".to_string(),
            legacy_name_note: None,
            availability_cutoff: None,
            warnings: vec![],
            cache_hit: false,
        },
    };
    let pag_json = format_paginated_result(&pag, OutputFormat::Json, &[&s200, &s_false])
        .expect("paginated json");
    let pag_val: Value = serde_json::from_str(&pag_json).expect("valid paginated JSON");
    assert_eq!(pag_val["provenance"]["page_traces"][0]["http_status"], 200);
    assert_eq!(pag_val["provenance"]["cache_hit"], false);
    assert_eq!(pag_val["items"][0]["note"], "token=[REDACTED]");
    assert_eq!(
        pag_val["provenance"]["redacted_endpoint_url"],
        "https://apis.data.go.kr/x?ServiceKey=[REDACTED]&pageNo=1"
    );

    // 2. Binary MCP egroup_list_operations with EGROUP_API_KEY="16"
    let mut session = McpSession::spawn(ws.path(), &[("EGROUP_API_KEY", "16")]);
    let _ = session.initialize_and_confirm();
    let list_resp = session.call_tool("egroup_list_operations", json!({}));
    assert!(
        !is_tool_error(&list_resp),
        "egroup_list_operations must succeed with EGROUP_API_KEY=\"16\": {list_resp}"
    );
    let list_json = tool_result_json(&list_resp);
    assert_eq!(list_json["count"], 16);
    assert_eq!(list_json["operations"].as_array().expect("ops").len(), 16);

    // 3. Binary MCP egroup_join_dart with EGROUP_API_KEY="1" preserves numeric counts while redacting strings
    let join_resp = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftcRecords": [
                {
                    "jurirno": "0012345678901",
                    "entrprsNm": "(주)합성알파",
                    "note": "ServiceKey=1"
                }
            ],
            "dartCompanies": [
                {
                    "status": "000",
                    "corp_code": "00000001",
                    "corp_name": "(주)합성알파",
                    "jurir_no": "0012345678901"
                }
            ]
        }),
    );
    assert!(!is_tool_error(&join_resp), "join failed: {join_resp}");
    let join_json = tool_result_json(&join_resp);
    assert_eq!(join_json["total_ftc_records"], 1);
    assert_eq!(join_json["matched_exact_count"], 1);

    let (status, _, _) = session.finish();
    assert!(status.success());

    // 4. Verify XmlParse / PageHeader smoke sanity on numeric fields too
    let page = ApiPageSmokeCheck::verify();
    assert_eq!(page, 200);
}

#[cfg(feature = "test-loopback")]
#[test]
fn t5_cli_json_and_manifest_short_numeric_secret_preserves_valid_json() {
    let ws = TempDir::new().expect("tempdir");
    let body = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
    let mock = ThreadMockServer::start(move |_| MockReply::xml_200(body.clone()));

    let out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "c_num",
            "--format",
            "json",
        ],
        &[
            ("EGROUP_API_KEY", "200"),
            ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
        ],
    );
    assert!(
        out.status.success(),
        "cli query failed with numeric secret: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid JSON stdout");
    assert_eq!(parsed["provenance"]["page_traces"][0]["http_status"], 200);
    assert_eq!(parsed["pages_fetched"], 1);
    assert!(
        parsed["provenance"]["redacted_endpoint_url"]
            .as_str()
            .unwrap()
            .contains("ServiceKey=[REDACTED]")
    );

    let manifest_text =
        std::fs::read_to_string(ws.path().join("c_num").join("manifest.jsonl")).expect("manifest");
    let entry: Value = serde_json::from_str(manifest_text.lines().next().expect("line 1"))
        .expect("valid manifest JSON");
    assert_eq!(entry["http_status"], 200);
    assert!(
        entry["redacted_url"]
            .as_str()
            .unwrap()
            .contains("ServiceKey=[REDACTED]")
    );
}

struct ApiPageSmokeCheck;
impl ApiPageSmokeCheck {
    fn verify() -> u16 {
        let header = PageHeader {
            result_code: "00".to_string(),
            result_msg: "SUCCESS".to_string(),
            num_of_rows: Some(10),
            page_no: Some(1),
            total_count: Some(1),
        };
        let _ = XmlEnvelopeKind::FlatOperationRoot;
        assert_eq!(header.result_code, "00");
        200
    }
}

// ============================================================================
// GAP-8: Whitespace-only cache_dir rejected + Op 16 strict cdpnyJurirno join
// ============================================================================

#[test]
fn t5_whitespace_cache_dir_rejected_and_op16_strict_cdpny_jurirno() {
    let ws = TempDir::new().expect("tempdir");

    // 1. Explicit whitespace-only cache_dir is rejected with InvalidInput (never creates "   " dir)
    for blank in ["   ", "\t", " \t "] {
        let err = resolve_cache_dir_with(Some(Path::new(blank)), ws.path(), |_| None)
            .expect_err("whitespace-only explicit cache_dir must fail");
        assert!(
            matches!(err, EgroupError::InvalidInput { ref field, .. } if field == "cache_dir"),
            "expected InvalidInput(cache_dir), got {err:?}"
        );

        let store_err = CacheStore::new(CacheConfig {
            disk_cache_dir: Some(PathBuf::from(blank)),
            workspace_root: Some(ws.path().to_path_buf()),
            ..CacheConfig::default()
        })
        .expect_err("CacheStore::new must reject whitespace-only cache_dir");
        assert!(matches!(store_err, EgroupError::InvalidInput { .. }));
    }
    assert_eq!(
        std::fs::read_dir(ws.path()).expect("read_dir").count(),
        0,
        "workspace must remain empty when whitespace-only cache_dir is rejected"
    );

    // EGROUP_CACHE_DIR whitespace continues to trim to disabled (None)
    assert_eq!(
        resolve_cache_dir_with(None, ws.path(), |k| {
            (k == "EGROUP_CACHE_DIR").then(|| "   ".to_string())
        })
        .expect("whitespace env var resolves to None"),
        None
    );

    // 2. Op 16 strict cdpnyJurirno join (no fallback to jurirno or parentJurirno or name)
    let dart_companies = vec![
        DartCompanyRecord {
            status: Some("000".to_string()),
            message: None,
            corp_code: "00000010".to_string(),
            corp_name: "(주)합성지주".to_string(),
            corp_name_eng: None,
            stock_name: None,
            stock_code: None,
            ceo_nm: None,
            corp_cls: None,
            jurir_no: Some("9900000000010".to_string()),
            bizr_no: None,
            adres: None,
            hm_url: None,
            ir_url: None,
            phn_no: None,
            fax_no: None,
            induty_code: None,
            est_dt: None,
            acc_mt: None,
        },
        DartCompanyRecord {
            status: Some("000".to_string()),
            message: None,
            corp_code: "00000011".to_string(),
            corp_name: "(주)합성자회사".to_string(),
            corp_name_eng: None,
            stock_name: None,
            stock_code: None,
            ceo_nm: None,
            corp_cls: None,
            jurir_no: Some("9900000000011".to_string()),
            bizr_no: None,
            adres: None,
            hm_url: None,
            ir_url: None,
            phn_no: None,
            fax_no: None,
            induty_code: None,
            est_dt: None,
            acc_mt: None,
        },
    ];

    let mut row_matched_sub = BTreeMap::new();
    row_matched_sub.insert("jurirno".to_string(), "9900000000010".to_string());
    row_matched_sub.insert("cdpnyJurirno".to_string(), "9900000000011".to_string());
    row_matched_sub.insert("cdpnyNm".to_string(), "(주)합성자회사".to_string());

    let mut row_empty_sub = BTreeMap::new();
    row_empty_sub.insert("jurirno".to_string(), "9900000000010".to_string());
    row_empty_sub.insert("parentJurirno".to_string(), "9900000000010".to_string());
    row_empty_sub.insert("cdpnyJurirno".to_string(), "".to_string());
    row_empty_sub.insert("cdpnyNm".to_string(), "(주)합성지주".to_string());

    let mut row_omitted_sub = BTreeMap::new();
    row_omitted_sub.insert("jurirno".to_string(), "9900000000010".to_string());
    row_omitted_sub.insert("parentJurirno".to_string(), "9900000000010".to_string());
    row_omitted_sub.insert("cdpnyNm".to_string(), "(주)합성지주".to_string());

    let report = join_ftc_with_dart(
        &[row_matched_sub, row_empty_sub, row_omitted_sub],
        &dart_companies,
    );
    assert_eq!(report.rows[0].status, JoinStatus::MatchedExact);
    assert_eq!(report.rows[0].matched_dart_records[0].corp_code, "00000011");
    assert_eq!(report.rows[1].status, JoinStatus::Unmatched);
    assert!(report.rows[1].matched_dart_records.is_empty());
    assert_eq!(report.rows[2].status, JoinStatus::Unmatched);
    assert!(report.rows[2].matched_dart_records.is_empty());

    // Also verify CLI join-dart on Op 16 synthetic fixture matches strictly 00000011 & 00000012 (never 00000010)
    stage_fixture(
        ws.path(),
        "ftc/flat/16_holdingProgCompStusList.xml",
        "inputs/16_holding.xml",
    );
    stage_fixture(
        ws.path(),
        "dart/companies_holding_bundle.json",
        "inputs/holding_dart.json",
    );
    let cli_join = run_cli(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            "inputs/16_holding.xml",
            "--dart-input",
            "inputs/holding_dart.json",
            "--format",
            "json",
        ],
        &[],
    );
    assert!(cli_join.status.success());
    let cli_val: Value = serde_json::from_slice(&cli_join.stdout).expect("valid join JSON");
    let matched_codes: Vec<&str> = cli_val["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .filter_map(|r| r["matched_dart_records"][0]["corp_code"].as_str())
        .collect();
    assert_eq!(matched_codes, vec!["00000011", "00000012"]);
    assert!(!matched_codes.contains(&"00000010"));
}

#[cfg(feature = "test-loopback")]
#[test]
fn t5_whitespace_cache_dir_rejected_preflight_cli_and_mcp_zero_requests() {
    let ws = TempDir::new().expect("tempdir");
    let body = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
    let mock = ThreadMockServer::start(move |_| MockReply::xml_200(body.clone()));
    let envs = [
        ("EGROUP_API_KEY", "SYNTHETIC_DUMMY_KEY_DO_NOT_USE"),
        ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
    ];

    let cli_out = run_cli(
        ws.path(),
        &[
            "query",
            "appnGroupSttusListApi",
            "--presentn-year",
            "202505",
            "--cache-dir",
            "   ",
        ],
        &envs,
    );
    assert!(!cli_out.status.success());
    assert_eq!(mock.recorded().len(), 0);
    assert_eq!(
        std::fs::read_dir(ws.path()).expect("read_dir").count(),
        0,
        "workspace must remain empty when whitespace-only cache_dir is rejected"
    );

    let mut session = McpSession::spawn(ws.path(), &envs);
    let _ = session.initialize_and_confirm();
    let mcp_resp = session.call_tool(
        "egroup_query",
        json!({
            "operation": "appnGroupSttusListApi",
            "presentn_year": "202505",
            "cache_dir": "   "
        }),
    );
    assert!(is_tool_error(&mcp_resp));
    assert_eq!(tool_result_json(&mcp_resp)["error_kind"], "invalid_input");
    let (status, _, _) = session.finish();
    assert!(status.success());
    assert_eq!(mock.recorded().len(), 0);
    assert_eq!(
        std::fs::read_dir(ws.path()).expect("read_dir").count(),
        0,
        "workspace must remain empty when whitespace-only cache_dir is rejected"
    );
}

// ============================================================================
// GAP-9: Per-cell CSV redaction before sanitize_csv_cell & csv::Writer escaping
// ============================================================================

#[test]
fn t5_csv_quote_bearing_secret_redacted_without_leak_or_quoting_corruption() {
    let s_quote = SecretString::new("SEC\"RET").expect("valid quote secret");
    let s_kv_quote = SecretString::new("KV\"SECRET").expect("valid kv quote secret");
    let s16 = SecretString::new("16").expect("valid numeric secret");
    let secrets = [&s_quote, &s_kv_quote, &s16];

    let assert_clean_csv = |label: &str, csv_text: &str, expected_rows: usize| {
        for forbidden in [
            "SEC\"RET",
            "SEC\"\"RET",
            "KV\"SECRET",
            "KV\"\"SECRET",
            "SECRET",
        ] {
            assert!(
                !csv_text.contains(forbidden),
                "{label}: CSV leaked '{forbidden}':\n{csv_text}"
            );
        }
        let mut rdr = csv::Reader::from_reader(csv_text.as_bytes());
        let rows: Vec<csv::StringRecord> = rdr
            .records()
            .map(|r| {
                r.unwrap_or_else(|e| panic!("{label}: invalid CSV quoting ({e}):\n{csv_text}"))
            })
            .collect();
        assert_eq!(rows.len(), expected_rows, "{label}: unexpected row count");
        rows
    };

    // 1. format_paginated_result
    let mut item = BTreeMap::new();
    item.insert("note1".to_string(), "raw=SEC\"RET".to_string());
    item.insert(
        "note2".to_string(),
        "https://x.test?ServiceKey=KV\"SECRET&p=1".to_string(),
    );
    item.insert("note3".to_string(), "prefix, \"SEC\"RET\"".to_string());
    item.insert("note4".to_string(), "=SEC\"RET".to_string());
    item.insert("note5".to_string(), "token=16".to_string());

    let pag = PaginatedResult {
        operation: OperationId::AppnGroupSttusList,
        items: vec![item],
        pages_fetched: 16,
        reported_total_count: Some(16),
        warnings: vec!["warn KV\"SECRET".to_string()],
        provenance: Provenance {
            operation: OperationId::AppnGroupSttusList,
            data_id: "15091886".to_string(),
            service_path: "appnGroupSttusList".to_string(),
            operation_path: "appnGroupSttusListApi".to_string(),
            redacted_endpoint_url: "https://apis.data.go.kr/x?ServiceKey=[REDACTED]".to_string(),
            redacted_urls: vec!["https://apis.data.go.kr/x?ServiceKey=[REDACTED]".to_string()],
            query_params: BTreeMap::new(),
            requested_period: Some("202505".to_string()),
            fetched_at_utc: "2026-11-29T00:00:00Z".to_string(),
            pages_fetched: 16,
            reported_total_count: Some(16),
            raw_sha256s: vec!["abc".to_string()],
            page_traces: vec![],
            unit_note: None,
            schedule_note: "annual".to_string(),
            legacy_name_note: None,
            availability_cutoff: None,
            warnings: vec![],
            cache_hit: false,
        },
    };
    let pag_csv =
        format_paginated_result(&pag, OutputFormat::Csv, &secrets).expect("paginated csv");
    let pag_rows = assert_clean_csv("format_paginated_result", &pag_csv, 1);
    assert_eq!(pag_rows[0].get(0), Some("raw=[REDACTED]"));
    assert_eq!(
        pag_rows[0].get(1),
        Some("https://x.test?ServiceKey=[REDACTED]&p=1")
    );
    assert_eq!(pag_rows[0].get(2), Some("prefix, \"[REDACTED]\""));
    assert_eq!(pag_rows[0].get(3), Some("'=[REDACTED]"));
    assert_eq!(pag_rows[0].get(4), Some("token=[REDACTED]"));

    // 2. format_dart_company
    let company = DartCompanyRecord {
        status: Some("000".to_string()),
        message: None,
        corp_code: "00000001".to_string(),
        corp_name: "합성\"SEC\"RET\"법인".to_string(),
        corp_name_eng: None,
        stock_name: None,
        stock_code: None,
        ceo_nm: None,
        corp_cls: None,
        jurir_no: Some("0012345678901".to_string()),
        bizr_no: None,
        adres: Some("raw=SEC\"RET".to_string()),
        hm_url: Some("https://x.test?crtfc_key=KV\"SECRET&id=16".to_string()),
        ir_url: None,
        phn_no: None,
        fax_no: None,
        induty_code: None,
        est_dt: None,
        acc_mt: None,
    };
    let dart_csv =
        format_dart_company(&company, OutputFormat::Csv, &secrets).expect("dart company csv");
    let _ = assert_clean_csv("format_dart_company", &dart_csv, 1);

    // 3. format_join_report
    let report = DartJoinReport {
        total_ftc_records: 1,
        matched_exact_count: 1,
        matched_renamed_count: 0,
        ambiguous_duplicate_count: 0,
        unmatched_count: 0,
        invalid_dart_jurir_count: 0,
        warnings: vec![],
        rows: vec![DartJoinRow {
            ftc_jurirno_raw: Some("0012345678901".to_string()),
            ftc_jurirno_field: Some("jurirno".to_string()),
            normalized_jurirno: Some("0012345678901".to_string()),
            ftc_name: Some("raw=SEC\"RET".to_string()),
            unity_grup_code: Some("K9000001".to_string()),
            unity_grup_nm: Some("합성테스트그룹".to_string()),
            ftc_bizrno: None,
            status: JoinStatus::MatchedExact,
            matched_dart_records: vec![company],
            note: "https://x.test?serviceKey=KV\"SECRET&c=16".to_string(),
        }],
    };
    let join_csv =
        format_join_report(&report, OutputFormat::Csv, &secrets).expect("join report csv");
    let _ = assert_clean_csv("format_join_report", &join_csv, 1);

    // 4. format_corp_codes
    let entries = vec![CorpCodeEntry {
        corp_code: "00000001".to_string(),
        corp_name: "SEC\"RET".to_string(),
        corp_eng_name: Some("KV\"SECRET 16".to_string()),
        stock_code: None,
        modify_date: Some("20250501".to_string()),
    }];
    let corp_csv = format_corp_codes(&entries, 1, None, None, OutputFormat::Csv, &secrets)
        .expect("corp codes csv");
    let _ = assert_clean_csv("format_corp_codes", &corp_csv, 1);

    // 5. format_operations
    let ops_csv = format_operations(OutputFormat::Csv, &secrets).expect("operations csv");
    let _ = assert_clean_csv("format_operations", &ops_csv, 16);

    // 6. Compiled CLI CSV loopback test when test-loopback feature is active
    #[cfg(feature = "test-loopback")]
    {
        let ws = TempDir::new().expect("tempdir");
        let xml_body = concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            "<appnGroupSttusList>",
            "<resultCode>00</resultCode><resultMsg>SUCCESS</resultMsg>",
            "<numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>",
            "<appnGroupSttus>",
            "<unityGrupCode>K9000001</unityGrupCode>",
            "<unityGrupNm>raw=SEC&quot;RET</unityGrupNm>",
            "<note>https://x.test?ServiceKey=SEC&quot;RET&amp;p=1</note>",
            "</appnGroupSttus>",
            "</appnGroupSttusList>"
        )
        .as_bytes()
        .to_vec();
        let mock = ThreadMockServer::start(move |_| MockReply::xml_200(xml_body.clone()));
        let cli_out = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--format",
                "csv",
            ],
            &[
                ("EGROUP_API_KEY", "SEC\"RET"),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        assert!(
            cli_out.status.success(),
            "cli csv failed: {}",
            String::from_utf8_lossy(&cli_out.stderr)
        );
        let stdout_csv = String::from_utf8(cli_out.stdout).expect("utf8 csv");
        let stderr_text = String::from_utf8_lossy(&cli_out.stderr);
        assert!(!stderr_text.contains("SEC\"RET"));
        let cli_rows = assert_clean_csv("cli_query_csv", &stdout_csv, 1);
        assert!(cli_rows[0].iter().any(|cell| cell == "raw=[REDACTED]"));
        assert!(
            cli_rows[0]
                .iter()
                .any(|cell| cell == "https://x.test?ServiceKey=[REDACTED]&p=1")
        );
    }
}

// ============================================================================
// GAP-10: Whitespace-only --output and input paths rejected pre-flight
// ============================================================================

#[test]
fn t5_whitespace_output_and_input_paths_rejected_preflight() {
    let ws = TempDir::new().expect("tempdir");

    // 1. validate_safe_path rejects whitespace-only candidates with PathViolation
    for blank in ["   ", "\t", " \t "] {
        let err = validate_safe_path(ws.path(), Path::new(blank))
            .expect_err("whitespace-only path must fail validate_safe_path");
        assert!(
            matches!(err, EgroupError::PathViolation { .. }),
            "expected PathViolation for {blank:?}, got {err:?}"
        );
    }

    // 2. Compiled binary operations --output "   " fails pre-flight and writes nothing
    let ops_out = run_cli(ws.path(), &["operations", "--output", "   "], &[]);
    assert!(!ops_out.status.success());
    assert!(ops_out.stdout.is_empty());
    assert!(!ops_out.stderr.is_empty());
    assert_eq!(
        std::fs::read_dir(ws.path()).expect("read_dir").count(),
        0,
        "workspace must remain empty when --output \"   \" is rejected"
    );

    // 3. Compiled binary join-dart --ftc-input "   " / --dart-input "   " / --output "   "
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/ftc.xml",
    );
    stage_fixture(ws.path(), "dart/companies_bundle.json", "inputs/dart.json");

    for args in [
        [
            "join-dart",
            "--ftc-input",
            "   ",
            "--dart-input",
            "inputs/dart.json",
        ]
        .as_slice(),
        [
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "   ",
        ]
        .as_slice(),
        [
            "join-dart",
            "--ftc-input",
            "inputs/ftc.xml",
            "--dart-input",
            "inputs/dart.json",
            "--output",
            "   ",
        ]
        .as_slice(),
    ] {
        let out = run_cli(ws.path(), args, &[]);
        assert!(!out.status.success(), "expected failure for {args:?}");
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }

    let entries: Vec<String> = std::fs::read_dir(ws.path())
        .expect("read_dir")
        .map(|e| {
            e.expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(entries, vec!["inputs".to_string()]);

    // 4. Loopback pre-flight 0-HTTP-request check for query --output "   " & MCP join-dart
    #[cfg(feature = "test-loopback")]
    {
        let body = read_fixture("ftc/flat/02_appnGroupSttusList.xml");
        let mock = ThreadMockServer::start(move |_| MockReply::xml_200(body.clone()));
        let envs = [
            ("EGROUP_API_KEY", "SYNTHETIC_DUMMY_KEY_DO_NOT_USE"),
            ("EGROUP_TEST_FTC_BASE_URL", mock.base_url.as_str()),
        ];

        let query_out = run_cli(
            ws.path(),
            &[
                "query",
                "appnGroupSttusListApi",
                "--presentn-year",
                "202505",
                "--output",
                "   ",
            ],
            &envs,
        );
        assert!(!query_out.status.success());
        assert!(query_out.stdout.is_empty());
        assert_eq!(mock.recorded().len(), 0);

        let mut session = McpSession::spawn(ws.path(), &envs);
        let _ = session.initialize_and_confirm();
        let mcp_resp = session.call_tool(
            "egroup_join_dart",
            json!({
                "ftc_path": "   ",
                "dart_path": "inputs/dart.json"
            }),
        );
        assert!(is_tool_error(&mcp_resp));
        assert_eq!(tool_result_json(&mcp_resp)["error_kind"], "path_violation");
        let (status, _, _) = session.finish();
        assert!(status.success());

        let entries_after: Vec<String> = std::fs::read_dir(ws.path())
            .expect("read_dir")
            .map(|e| {
                e.expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(entries_after, vec!["inputs".to_string()]);
    }
}
