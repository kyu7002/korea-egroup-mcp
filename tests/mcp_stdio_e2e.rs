use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use tempfile::TempDir;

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
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("e2e")
}

fn read_fixture_bytes(rel: &str) -> Vec<u8> {
    let path = fixtures_root().join(rel);
    std::fs::read(&path)
        .unwrap_or_else(|err| panic!("failed to read fixture {}: {err}", path.display()))
}

fn stage_fixture(workspace_root: &Path, fixture_rel: &str, dest_rel: &str) -> PathBuf {
    let bytes = read_fixture_bytes(fixture_rel);
    let dest = workspace_root.join(dest_rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).expect("create staged fixture parent");
    }
    std::fs::write(&dest, bytes).expect("write staged fixture");
    dest
}

fn assert_valid_jsonrpc_line(line: &str) -> Value {
    let val: Value = serde_json::from_str(line)
        .unwrap_or_else(|err| panic!("non-JSON line emitted on stdout: {err}; line={line:?}"));
    assert_eq!(
        val.get("jsonrpc").and_then(Value::as_str),
        Some("2.0"),
        "stdout JSON line missing jsonrpc=\"2.0\": {line}"
    );
    val
}

fn assert_zero_secret_leaks_text(haystack: &str, stream_name: &str, secrets: &[&str]) {
    for raw in secrets {
        assert!(
            !haystack.contains(raw),
            "raw secret '{raw}' leaked in {stream_name}: {haystack}"
        );
        let pct_upper = raw
            .replace('%', "%25")
            .replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D");
        if pct_upper != *raw {
            assert!(
                !haystack.contains(&pct_upper),
                "percent-encoded secret '{pct_upper}' leaked in {stream_name}: {haystack}"
            );
        }
        let pct_lower = pct_upper.to_ascii_lowercase();
        if pct_lower != *raw {
            assert!(
                !haystack.to_ascii_lowercase().contains(&pct_lower),
                "lowercase percent-encoded secret leaked in {stream_name}: {haystack}"
            );
        }
    }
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
        let stdin = self.stdin.as_mut().expect("stdin still open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .expect("write raw line to MCP stdin");
    }

    fn send_notification(&mut self, method: &str, params: Option<Value>) {
        let mut payload = json!({
            "jsonrpc": "2.0",
            "method": method,
        });
        if let Some(p) = params {
            payload
                .as_object_mut()
                .expect("object")
                .insert("params".to_string(), p);
        }
        let encoded = serde_json::to_string(&payload).expect("serialize notification");
        self.send_raw_line(&encoded);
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
            let bytes = self
                .stdout_reader
                .read_line(&mut line)
                .expect("read stdout line");
            assert!(
                bytes > 0,
                "unexpected EOF on MCP stdout while waiting for response id={id} (method={method}); prior stdout={:?}",
                self.stdout_lines
            );
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            self.stdout_lines.push(trimmed.to_string());
            let parsed = assert_valid_jsonrpc_line(trimmed);
            if parsed.get("id").and_then(Value::as_i64) == Some(id) {
                return parsed;
            }
        }
    }

    fn initialize_and_confirm(&mut self) -> Value {
        let init_resp = self.request(
            "initialize",
            Some(json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {
                    "name": "korea-egroup-mcp-e2e-test",
                    "version": "0.1.0"
                }
            })),
        );
        self.send_notification("notifications/initialized", None);
        init_resp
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

    fn finish(mut self, secrets: &[&str]) -> (ExitStatus, Vec<String>, String) {
        drop(self.stdin.take());

        loop {
            let mut line = String::new();
            let bytes = self
                .stdout_reader
                .read_line(&mut line)
                .expect("drain remaining stdout");
            if bytes == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let _ = assert_valid_jsonrpc_line(trimmed);
            self.stdout_lines.push(trimmed.to_string());
        }

        let status = self.child.wait().expect("wait for MCP child");
        let stderr_text = self
            .stderr_handle
            .take()
            .expect("stderr thread")
            .join()
            .expect("join stderr thread");

        let joined_stdout = self.stdout_lines.join("\n");
        assert_zero_secret_leaks_text(&joined_stdout, "stdout", secrets);
        assert_zero_secret_leaks_text(&stderr_text, "stderr", secrets);

        (status, self.stdout_lines, stderr_text)
    }
}

fn tool_result_json(resp: &Value) -> Value {
    let result = resp
        .get("result")
        .unwrap_or_else(|| panic!("expected JSON-RPC result, got: {resp}"));
    if let Some(structured) = result.get("structuredContent") {
        return structured.clone();
    }
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("expected text content in tool result: {resp}"));
    serde_json::from_str(text)
        .unwrap_or_else(|err| panic!("tool text content is not JSON ({err}): {text}"))
}

fn is_tool_error(resp: &Value) -> bool {
    resp.get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Value::as_bool)
        == Some(true)
}

#[test]
fn mcp_offline_initialize_tools_list_and_schema_hygiene() {
    let ws = TempDir::new().expect("tempdir");
    let mut session = McpSession::spawn(ws.path(), &[]);

    let init = session.initialize_and_confirm();
    let init_res = init.get("result").expect("initialize result");
    assert_eq!(init_res["serverInfo"]["name"], "korea-egroup-mcp");
    assert!(init_res["capabilities"]["tools"].is_object());

    let list = session.request("tools/list", Some(json!({})));
    let tools = list["result"]["tools"]
        .as_array()
        .expect("tools array in tools/list");
    assert_eq!(tools.len(), 5, "must expose exactly 5 tools");

    let expected = [
        ("egroup_list_operations", false),
        ("egroup_get_public_ym", true),
        ("egroup_query", true),
        ("egroup_join_dart", false),
        ("egroup_lookup_opendart", true),
    ];

    for (expected_name, expected_open_world) in expected {
        let tool = tools
            .iter()
            .find(|t| t["name"] == expected_name)
            .unwrap_or_else(|| panic!("missing tool '{expected_name}' in {tools:?}"));
        let ann = &tool["annotations"];
        assert_eq!(ann["readOnlyHint"], true, "{expected_name} readOnlyHint");
        assert_eq!(
            ann["destructiveHint"], false,
            "{expected_name} destructiveHint"
        );
        assert_eq!(
            ann["idempotentHint"], true,
            "{expected_name} idempotentHint"
        );
        assert_eq!(
            ann["openWorldHint"], expected_open_world,
            "{expected_name} openWorldHint"
        );

        let schema_str = serde_json::to_string(&tool["inputSchema"]).expect("serialize schema");
        let lower_props: Vec<String> = tool["inputSchema"]["properties"]
            .as_object()
            .map(|m| m.keys().map(|k| k.to_ascii_lowercase()).collect())
            .unwrap_or_default();
        for forbidden in [
            "api_key",
            "apikey",
            "service_key",
            "servicekey",
            "crtfc_key",
            "crtfckey",
            "dart_key",
            "dartkey",
            "egroup_api_key",
        ] {
            assert!(
                !lower_props.iter().any(|k| k == forbidden),
                "tool '{expected_name}' inputSchema must not accept key field '{forbidden}': {schema_str}"
            );
        }
    }

    let (status, stdout_lines, _stderr) = session.finish(&[]);
    assert!(status.success(), "expected clean exit 0 on EOF");
    assert!(stdout_lines.len() >= 2);
}

#[test]
fn mcp_offline_list_operations_full_and_filtered() {
    let ws = TempDir::new().expect("tempdir");
    let mut session = McpSession::spawn(ws.path(), &[]);
    let _ = session.initialize_and_confirm();

    let all_resp = session.call_tool("egroup_list_operations", json!({}));
    assert!(!is_tool_error(&all_resp));
    let all_json = tool_result_json(&all_resp);
    assert_eq!(all_json["count"], 16);
    let ops = all_json["operations"].as_array().expect("operations array");
    assert_eq!(ops.len(), 16);
    assert!(
        ops.iter()
            .any(|op| op["operation_path"] == "holdingProgCompStusListApi")
    );
    assert!(
        ops.iter()
            .any(|op| op["operation_path"] == "innerQotaEqltrmCmprUnityListApi")
    );
    assert!(
        ops.iter()
            .any(|op| op["operation_path"] == "innerQotaEqltrmCmprAssetsListApi")
    );

    let filtered_resp = session.call_tool("egroup_list_operations", json!({ "filter": "holding" }));
    assert!(!is_tool_error(&filtered_resp));
    let filtered_json = tool_result_json(&filtered_resp);
    assert_eq!(filtered_json["count"], 2);

    let (status, _stdout_lines, _stderr) = session.finish(&[]);
    assert!(status.success());
}

#[test]
fn mcp_offline_join_dart_files_inline_traps_and_path_traversal() {
    let ws = TempDir::new().expect("tempdir");
    stage_fixture(
        ws.path(),
        "ftc/flat/05_affiliationCompSttusList.xml",
        "inputs/affi.xml",
    );
    stage_fixture(
        ws.path(),
        "dart/companies_bundle.json",
        "inputs/companies_bundle.json",
    );
    std::fs::write(
        ws.path().join("inputs/CORPCODE.xml"),
        r#"<?xml version="1.0" encoding="UTF-8"?><result><list><corp_code>00000001</corp_code><corp_name>(주)합성알파</corp_name></list></result>"#.as_bytes(),
    )
    .expect("write synthetic CORPCODE.xml");

    let mut session = McpSession::spawn(ws.path(), &[]);
    let _ = session.initialize_and_confirm();

    // 1) File-based join: MatchedExact, MatchedRenamed, AmbiguousDuplicate, Unmatched (same-name trap), hyphenated normalized
    let file_join = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftc_path": "inputs/affi.xml",
            "dart_path": "inputs/companies_bundle.json"
        }),
    );
    assert!(!is_tool_error(&file_join), "unexpected error: {file_join}");
    let report = tool_result_json(&file_join);
    assert_eq!(report["total_ftc_records"], 5);
    assert_eq!(report["matched_exact_count"], 2);
    assert_eq!(report["matched_renamed_count"], 1);
    assert_eq!(report["ambiguous_duplicate_count"], 1);
    assert_eq!(report["unmatched_count"], 1);

    let rows = report["rows"].as_array().expect("rows");
    let trap_row = rows
        .iter()
        .find(|r| r["ftc_name"] == "(주)동명이인함정")
        .expect("same-name trap row");
    assert_eq!(
        trap_row["status"], "Unmatched",
        "same-name trap MUST remain Unmatched"
    );

    // 2) Inline join with camelCase aliases
    let inline_join = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftcRecords": [
                {
                    "jurirno": "0012345678901",
                    "entrprsNm": "(주)합성알파",
                    "unityGrupCode": "K9000001"
                },
                {
                    "jurirno": "9900000000002",
                    "entrprsNm": "(주)합성베타구명",
                    "unityGrupCode": "K9000001"
                }
            ],
            "dartCompanies": [
                {
                    "status": "000",
                    "corp_code": "00000001",
                    "corp_name": "(주)합성알파",
                    "jurir_no": "0012345678901",
                    "stock_code": "000101"
                },
                {
                    "status": "000",
                    "corp_code": "00000002",
                    "corp_name": "(주)합성베타신명",
                    "jurir_no": "990000-0000002",
                    "stock_code": "000202"
                }
            ]
        }),
    );
    assert!(!is_tool_error(&inline_join));
    let inline_report = tool_result_json(&inline_join);
    assert_eq!(inline_report["matched_exact_count"], 1);
    assert_eq!(inline_report["matched_renamed_count"], 1);

    // 3) CORPCODE.xml rejected in dart_path
    let corpcode_reject = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftc_path": "inputs/affi.xml",
            "dart_path": "inputs/CORPCODE.xml"
        }),
    );
    assert!(is_tool_error(&corpcode_reject));
    let corpcode_err = tool_result_json(&corpcode_reject);
    assert!(
        corpcode_err["error"]
            .as_str()
            .unwrap_or("")
            .contains("CORPCODE.xml")
    );

    // 4) Path traversal rejected
    let traversal = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftc_path": "../outside.json",
            "dart_path": "inputs/companies_bundle.json"
        }),
    );
    assert!(is_tool_error(&traversal));
    let traversal_err = tool_result_json(&traversal);
    assert_eq!(traversal_err["error_kind"], "path_violation");

    // 5) External absolute path rejected
    let external_path = std::env::temp_dir().join("outside_egroup_mcp.json");
    let external = session.call_tool(
        "egroup_join_dart",
        json!({
            "ftc_path": "inputs/affi.xml",
            "dart_path": external_path.to_string_lossy()
        }),
    );
    assert!(is_tool_error(&external));
    assert_eq!(tool_result_json(&external)["error_kind"], "path_violation");

    // 6) Invalid XOR rejected
    let bad_xor = session.call_tool("egroup_join_dart", json!({}));
    assert!(is_tool_error(&bad_xor));

    let (status, _stdout_lines, _stderr) = session.finish(&[]);
    assert!(status.success());
}

#[test]
fn mcp_offline_error_handling_and_protocol_resilience() {
    let ws = TempDir::new().expect("tempdir");
    let mut session = McpSession::spawn(ws.path(), &[("RUST_LOG", "debug")]);

    // 1) Pre-initialize tools/call MUST return protocol error without crashing
    let pre_init = session.call_tool("egroup_list_operations", json!({}));
    assert!(
        pre_init.get("error").is_some(),
        "pre-initialize tools/call must return JSON-RPC error: {pre_init}"
    );

    // Server stays alive and initializes normally
    let init = session.initialize_and_confirm();
    assert!(init.get("result").is_some());

    // 2) Typo operation rejected cleanly
    let typo = session.call_tool(
        "egroup_query",
        json!({
            "operation": "holdingProgCompSttusListApi",
            "presentnYm": "202412"
        }),
    );
    assert!(is_tool_error(&typo));
    let typo_json = tool_result_json(&typo);
    assert_eq!(typo_json["error_kind"], "invalid_input");
    assert!(
        typo_json["error"]
            .as_str()
            .unwrap_or("")
            .contains("unknown operation")
    );

    // 3) Ambiguous service_path rejected cleanly
    let ambiguous = session.call_tool(
        "egroup_query",
        json!({
            "operation": "innerQotaEqltrmCmprList"
        }),
    );
    assert!(is_tool_error(&ambiguous));
    assert!(
        tool_result_json(&ambiguous)["error"]
            .as_str()
            .unwrap_or("")
            .contains("ambiguous")
    );

    // 4) camelCase invalid param presentnYear='BAD'
    let bad_param = session.call_tool(
        "egroup_query",
        json!({
            "operation": "appnGroupSttusListApi",
            "presentnYear": "BAD"
        }),
    );
    assert!(is_tool_error(&bad_param));
    assert_eq!(tool_result_json(&bad_param)["error_kind"], "invalid_input");

    // 5) Missing API keys across all 3 online tools -> isError: true, server stays alive
    let missing_ftc_query = session.call_tool(
        "egroup_query",
        json!({
            "operation": "appnGroupSttusListApi",
            "presentn_year": "202405"
        }),
    );
    assert!(is_tool_error(&missing_ftc_query));
    assert_eq!(
        tool_result_json(&missing_ftc_query)["error_kind"],
        "missing_api_key"
    );

    let missing_ftc_ym = session.call_tool("egroup_get_public_ym", json!({}));
    assert!(is_tool_error(&missing_ftc_ym));
    assert_eq!(
        tool_result_json(&missing_ftc_ym)["error_kind"],
        "missing_api_key"
    );

    let missing_dart = session.call_tool(
        "egroup_lookup_opendart",
        json!({
            "mode": "company",
            "corp_code": "00000001"
        }),
    );
    assert!(is_tool_error(&missing_dart));
    assert_eq!(
        tool_result_json(&missing_dart)["error_kind"],
        "missing_api_key"
    );

    // 6) Nonexistent tool returns -32602 JSON-RPC error
    let nonexistent = session.call_tool("egroup_write_something", json!({}));
    assert_eq!(
        nonexistent["error"]["code"].as_i64(),
        Some(-32602),
        "expected -32602 for unknown tool: {nonexistent}"
    );

    // 7) Malformed JSON line followed by valid tools/list recovers cleanly with pure JSON-RPC stdout
    session.send_raw_line("{bad json");
    let recovered = session.request("tools/list", Some(json!({})));
    assert_eq!(
        recovered["result"]["tools"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0),
        5
    );

    let (status, _stdout_lines, stderr_text) = session.finish(&[]);
    assert!(status.success());
    assert!(
        !stderr_text.is_empty(),
        "expected RUST_LOG=debug tracing diagnostics on stderr"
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

        fn status_xml(status: u16, body: Vec<u8>) -> Self {
            Self {
                status,
                headers: vec![(
                    "Content-Type".into(),
                    "application/xml; charset=utf-8".into(),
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
        recorded: Arc<Mutex<Vec<RecordedRequest>>>,
        shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl MockServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(&RecordedRequest) -> MockResponse + Send + Sync + 'static,
        {
            let recorded = Arc::new(Mutex::new(Vec::new()));
            let recorded_clone = Arc::clone(&recorded);
            let handler = Arc::new(handler);
            let (addr_tx, addr_rx) = std::sync::mpsc::channel();
            let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel();

            let join = std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("mock tokio runtime");
                rt.block_on(async move {
                    let listener = TcpListener::bind("127.0.0.1:0")
                        .await
                        .expect("bind loopback");
                    let addr = listener.local_addr().expect("local addr");
                    addr_tx.send(format!("http://{addr}")).expect("send addr");

                    loop {
                        tokio::select! {
                            _ = &mut shutdown_rx => break,
                            accepted = listener.accept() => {
                                let Ok((mut stream, _)) = accepted else { break };
                                let recorded_inner = Arc::clone(&recorded_clone);
                                let handler_inner = Arc::clone(&handler);
                                tokio::spawn(async move {
                                    let mut buf = Vec::with_capacity(4096);
                                    let mut tmp = [0u8; 1024];
                                    loop {
                                        let Ok(n) = stream.read(&mut tmp).await else { return };
                                        if n == 0 {
                                            return;
                                        }
                                        buf.extend_from_slice(&tmp[..n]);
                                        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 65536 {
                                            break;
                                        }
                                    }
                                    let head = String::from_utf8_lossy(&buf);
                                    let request_line = head.lines().next().unwrap_or("");
                                    let mut parts = request_line.split_whitespace();
                                    let method = parts.next().unwrap_or("").to_string();
                                    let target = parts.next().unwrap_or("/");
                                    let (path, raw_query) = match target.split_once('?') {
                                        Some((p, q)) => (p.to_string(), q.to_string()),
                                        None => (target.to_string(), String::new()),
                                    };
                                    let parsed_url = url::Url::parse(&format!("http://127.0.0.1{target}"))
                                        .unwrap_or_else(|_| url::Url::parse("http://127.0.0.1/").unwrap());
                                    let query_params: Vec<(String, String)> = parsed_url
                                        .query_pairs()
                                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                                        .collect();

                                    let req = RecordedRequest {
                                        method,
                                        path,
                                        raw_query,
                                        query_params,
                                    };
                                    recorded_inner.lock().expect("lock").push(req.clone());
                                    let resp = handler_inner(&req);

                                    let reason = match resp.status {
                                        200 => "OK",
                                        403 => "Forbidden",
                                        _ => "Error",
                                    };
                                    let mut wire = format!(
                                        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                                        resp.status,
                                        reason,
                                        resp.body.len()
                                    );
                                    for (k, v) in &resp.headers {
                                        wire.push_str(&format!("{k}: {v}\r\n"));
                                    }
                                    wire.push_str("\r\n");
                                    let _ = stream.write_all(wire.as_bytes()).await;
                                    let _ = stream.write_all(&resp.body).await;
                                    let _ = stream.shutdown().await;
                                });
                            }
                        }
                    }
                });
            });

            let base_url = addr_rx.recv().expect("receive mock addr");
            Self {
                base_url,
                recorded,
                shutdown_tx: Some(shutdown_tx),
                join: Some(join),
            }
        }

        fn start_sequence(responses: Vec<MockResponse>) -> Self {
            let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
            Self::start(move |_| {
                queue
                    .lock()
                    .expect("queue lock")
                    .pop_front()
                    .unwrap_or_else(|| {
                        MockResponse::status_xml(500, b"<error>unexpected request</error>".to_vec())
                    })
            })
        }

        fn requests(&self) -> Vec<RecordedRequest> {
            self.recorded.lock().expect("lock").clone()
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            if let Some(tx) = self.shutdown_tx.take() {
                let _ = tx.send(());
            }
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    #[test]
    fn mcp_loopback_get_public_ym_camelcase_and_check_ym() {
        let ws = TempDir::new().expect("tempdir");
        let ym_xml = read_fixture_bytes("ftc/flat/01_publicYmList.xml");
        let mock = MockServer::start_sequence(vec![
            MockResponse::xml(ym_xml.clone()),
            MockResponse::xml(ym_xml),
        ]);
        let dummy_key = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";

        let mut session = McpSession::spawn(
            ws.path(),
            &[
                ("EGROUP_API_KEY", dummy_key),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
            ],
        );
        let _ = session.initialize_and_confirm();

        let resp = session.call_tool(
            "egroup_get_public_ym",
            json!({
                "jobSeCode": "0003",
                "checkYm": "202412"
            }),
        );
        assert!(!is_tool_error(&resp), "unexpected error: {resp}");
        let body = tool_result_json(&resp);
        assert_eq!(body["operation"], "publicYmListApi");
        assert!(
            body["items"]
                .as_array()
                .expect("items")
                .iter()
                .any(|item| item["othbcYm"] == "202412")
        );

        let missing_check = session.call_tool(
            "egroup_get_public_ym",
            json!({
                "job_se_code": "0001",
                "check_ym": "209912"
            }),
        );
        assert!(!is_tool_error(&missing_check));
        let missing_json = tool_result_json(&missing_check);
        assert!(
            missing_json["warnings"]
                .as_array()
                .expect("warnings")
                .iter()
                .any(|w| w.as_str().unwrap_or("").contains("209912"))
        );

        let (status, _stdout_lines, _stderr) = session.finish(&[dummy_key]);
        assert!(status.success());

        let reqs = mock.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].method, "GET");
        assert_eq!(reqs[0].path, "/publicYmList/publicYmListApi");
        assert!(reqs[0].raw_query.contains("ServiceKey="));
        assert!(
            reqs[0]
                .query_params
                .iter()
                .any(|(k, v)| k == "jobSeCode" && v == "0003")
        );
    }

    #[test]
    fn mcp_loopback_query_url_exceptions_cutoff_error_classification_and_cache() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_key = "SYNTHETIC+KEY/TEST=01";

        let mock = MockServer::start(|req| match req.path.as_str() {
            "/holdingProgCompSttusList/holdingProgCompStusListApi" => MockResponse::xml(
                read_fixture_bytes("ftc/flat/16_holdingProgCompStusList.xml"),
            ),
            "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprUnityListApi" => MockResponse::xml(
                read_fixture_bytes("ftc/flat/13_innerQotaEqltrmCmprUnityList.xml"),
            ),
            "/innerQotaEqltrmCmprList/innerQotaEqltrmCmprAssetsListApi" => MockResponse::xml(
                read_fixture_bytes("ftc/flat/14_innerQotaEqltrmCmprAssetsList.xml"),
            ),
            "/typeOfBusinessCompSttusList/typeOfBusinessCompSttusListApi" => MockResponse::xml(
                read_fixture_bytes("ftc/errors/15091902_post_202305_empty.xml"),
            ),
            "/publicYmList/publicYmListApi" => {
                MockResponse::xml(read_fixture_bytes("ftc/flat/01_publicYmList.xml"))
            }
            "/appnGroupSttusList/appnGroupSttusListApi" => MockResponse::status_xml(
                403,
                read_fixture_bytes("ftc/errors/http_403_unregistered_key_30.xml"),
            ),
            "/appnGroupAssetsList/appnGroupAssetsListApi" => MockResponse::xml(read_fixture_bytes(
                "ftc/errors/empty_normal_totalCount_0.xml",
            )),
            "/financeCompSttusList/financeCompSttusListApi" => MockResponse::xml(
                read_fixture_bytes("ftc/edge/comma_and_leading_zeros_finance.xml"),
            ),
            _ => MockResponse::status_xml(404, b"<error>not found</error>".to_vec()),
        });

        let mut session = McpSession::spawn(
            ws.path(),
            &[
                ("EGROUP_API_KEY", dummy_key),
                ("EGROUP_TEST_FTC_BASE_URL", &mock.base_url),
                ("RUST_LOG", "trace"),
            ],
        );
        let _ = session.initialize_and_confirm();

        // 1) URL Exception #1 (holdingProgCompStusListApi)
        let exc1 = session.call_tool(
            "egroup_query",
            json!({
                "operation": "holdingProgCompStusListApi",
                "presentnYm": "202412"
            }),
        );
        assert!(!is_tool_error(&exc1), "exc1 failed: {exc1}");
        assert_eq!(
            tool_result_json(&exc1)["operation"],
            "holdingProgCompStusListApi"
        );

        // 2) URL Exception #2a & #2b
        let exc2a = session.call_tool(
            "egroup_query",
            json!({
                "operation": "innerQotaEqltrmCmprUnityListApi",
                "unityGrupCode": "K9000001"
            }),
        );
        assert!(!is_tool_error(&exc2a));
        let exc2b = session.call_tool(
            "egroup_query",
            json!({
                "operation": "innerQotaEqltrmCmprAssetsListApi",
                "presentnYm": "202408"
            }),
        );
        assert!(!is_tool_error(&exc2b));

        // 3) 15091902 post-202305 cutoff + check_freshness deduplication
        let cutoff_resp = session.call_tool(
            "egroup_query",
            json!({
                "operation": "typeOfBusinessCompSttusListApi",
                "presentn_year": "202405",
                "check_freshness": true
            }),
        );
        assert!(!is_tool_error(&cutoff_resp));
        let cutoff_warnings = tool_result_json(&cutoff_resp)["warnings"]
            .as_array()
            .expect("warnings")
            .clone();
        let cutoff_count = cutoff_warnings
            .iter()
            .filter(|w| w.as_str().unwrap_or("").contains("202305"))
            .count();
        assert_eq!(
            cutoff_count, 1,
            "expected deduplicated 202305 cutoff warning"
        );

        // 4) HTTP 403 -> isError: true vs normal empty totalCount=0 -> isError: false
        let err_403 = session.call_tool(
            "egroup_query",
            json!({
                "operation": "appnGroupSttusListApi",
                "presentn_year": "202405"
            }),
        );
        assert!(is_tool_error(&err_403));
        assert_eq!(tool_result_json(&err_403)["error_kind"], "http_auth_denied");

        let normal_empty = session.call_tool(
            "egroup_query",
            json!({
                "operation": "appnGroupAssetsListApi",
                "presentn_year": "202405"
            }),
        );
        assert!(!is_tool_error(&normal_empty));
        let empty_json = tool_result_json(&normal_empty);
        assert_eq!(empty_json["reported_total_count"], 0);
        assert!(empty_json["items"].as_array().expect("items").is_empty());

        // 5) Cache hit + lossless comma/leading-zero preservation + cache_dir traversal rejection
        let count_before_cache = mock.requests().len();
        let cached1 = session.call_tool(
            "egroup_query",
            json!({
                "operation": "financeCompSttusListApi",
                "presentn_year": "202405",
                "cacheDir": "cache_mcp"
            }),
        );
        assert!(!is_tool_error(&cached1));
        let cached_json = tool_result_json(&cached1);
        assert_eq!(cached_json["items"][0]["jurirno"], "0012345678901");
        assert_eq!(mock.requests().len(), count_before_cache + 1);

        let cached2 = session.call_tool(
            "egroup_query",
            json!({
                "operation": "financeCompSttusListApi",
                "presentn_year": "202405",
                "cache_dir": "cache_mcp"
            }),
        );
        assert!(!is_tool_error(&cached2));
        assert_eq!(
            mock.requests().len(),
            count_before_cache + 1,
            "second identical query must be served from disk cache with 0 extra HTTP requests"
        );

        let bad_cache = session.call_tool(
            "egroup_query",
            json!({
                "operation": "financeCompSttusListApi",
                "presentn_year": "202405",
                "cache_dir": "../outside_cache"
            }),
        );
        assert!(is_tool_error(&bad_cache));
        assert_eq!(tool_result_json(&bad_cache)["error_kind"], "path_violation");
        assert_eq!(mock.requests().len(), count_before_cache + 1);

        let (status, _stdout_lines, _stderr) = session.finish(&[dummy_key]);
        assert!(status.success());

        // Verify zero double encoding on wire & lowercase serviceKey on Exception #1/#2
        let reqs = mock.requests();
        for req in &reqs {
            assert_eq!(req.method, "GET");
            assert!(
                !req.raw_query.contains("%252B") && !req.raw_query.contains("%252F"),
                "double-encoded query detected: {}",
                req.raw_query
            );
        }
        let exc1_req = reqs
            .iter()
            .find(|r| r.path == "/holdingProgCompSttusList/holdingProgCompStusListApi")
            .expect("exc1 request");
        assert!(exc1_req.raw_query.contains("serviceKey="));

        // Verify manifest.jsonl has redacted URLs
        let manifest_path = ws.path().join("cache_mcp").join("manifest.jsonl");
        let manifest_text = std::fs::read_to_string(&manifest_path).expect("manifest.jsonl");
        assert_zero_secret_leaks_text(&manifest_text, "manifest.jsonl", &[dummy_key]);
    }

    #[test]
    fn mcp_loopback_opendart_company_corpcode_and_zip_limits() {
        let ws = TempDir::new().expect("tempdir");
        let dummy_dart_key = "SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000";

        let call_idx = Arc::new(Mutex::new(0usize));
        let call_idx_clone = Arc::clone(&call_idx);
        let mock = MockServer::start(move |req| match req.path.as_str() {
            "/company.json" => {
                MockResponse::json(read_fixture_bytes("dart/company_exact_00000001.json"))
            }
            "/corpCode.xml" => {
                let mut idx = call_idx_clone.lock().expect("lock");
                *idx += 1;
                if *idx == 1 {
                    MockResponse::zip(read_fixture_bytes("dart/corp_code_valid.zip"))
                } else {
                    MockResponse::zip(read_fixture_bytes("dart/corp_code_bomb_multi_entry.zip"))
                }
            }
            _ => MockResponse::status_xml(404, b"<error>not found</error>".to_vec()),
        });

        let mut session = McpSession::spawn(
            ws.path(),
            &[
                ("DART_API_KEY", dummy_dart_key),
                ("EGROUP_TEST_OPENDART_BASE_URL", &mock.base_url),
            ],
        );
        let _ = session.initialize_and_confirm();

        let company = session.call_tool(
            "egroup_lookup_opendart",
            json!({
                "mode": "company",
                "corpCode": "00000001"
            }),
        );
        assert!(!is_tool_error(&company), "company failed: {company}");
        let company_json = tool_result_json(&company);
        assert_eq!(company_json["companies"][0]["jurir_no"], "0012345678901");
        assert_eq!(company_json["companies"][0]["stock_code"], "000101");

        let corp_codes = session.call_tool(
            "egroup_lookup_opendart",
            json!({
                "mode": "corp_code",
                "query": "합성"
            }),
        );
        assert!(
            !is_tool_error(&corp_codes),
            "corp_code failed: {corp_codes}"
        );
        let codes_json = tool_result_json(&corp_codes);
        assert!(codes_json["filtered_count"].as_u64().unwrap_or(0) >= 1);

        // Multi-entry ZIP (12 entries) rejected by default max_zip_entries = 10
        let bomb = session.call_tool(
            "egroup_lookup_opendart",
            json!({
                "mode": "corp_code"
            }),
        );
        assert!(is_tool_error(&bomb));
        assert_eq!(tool_result_json(&bomb)["error_kind"], "zip_limit_exceeded");

        let (status, _stdout_lines, _stderr) = session.finish(&[dummy_dart_key]);
        assert!(status.success());
    }

    #[test]
    fn mcp_loopback_full_five_tool_session_t4_06() {
        let ws = TempDir::new().expect("tempdir");
        stage_fixture(
            ws.path(),
            "ftc/flat/05_affiliationCompSttusList.xml",
            "inputs/affi.xml",
        );
        stage_fixture(
            ws.path(),
            "dart/companies_bundle.json",
            "inputs/companies.json",
        );

        let dummy_ftc = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";
        let dummy_dart = "SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000";

        let ftc_mock = MockServer::start(|req| match req.path.as_str() {
            "/publicYmList/publicYmListApi" => {
                MockResponse::xml(read_fixture_bytes("ftc/flat/01_publicYmList.xml"))
            }
            "/appnGroupSttusList/appnGroupSttusListApi" => {
                MockResponse::xml(read_fixture_bytes("ftc/flat/02_appnGroupSttusList.xml"))
            }
            _ => MockResponse::status_xml(404, b"<error>unexpected</error>".to_vec()),
        });
        let dart_mock = MockServer::start(|req| match req.path.as_str() {
            "/company.json" => {
                MockResponse::json(read_fixture_bytes("dart/company_exact_00000001.json"))
            }
            _ => MockResponse::status_xml(404, b"<error>unexpected</error>".to_vec()),
        });

        let mut session = McpSession::spawn(
            ws.path(),
            &[
                ("EGROUP_API_KEY", dummy_ftc),
                ("OPENDART_API_KEY", dummy_dart),
                ("EGROUP_TEST_FTC_BASE_URL", &ftc_mock.base_url),
                ("EGROUP_TEST_OPENDART_BASE_URL", &dart_mock.base_url),
            ],
        );

        let _ = session.initialize_and_confirm();
        let list = session.request("tools/list", Some(json!({})));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 5);

        let r1 = session.call_tool("egroup_list_operations", json!({}));
        assert!(!is_tool_error(&r1));

        let r2 = session.call_tool("egroup_get_public_ym", json!({ "job_se_code": "0001" }));
        assert!(!is_tool_error(&r2));

        let r3 = session.call_tool(
            "egroup_query",
            json!({
                "operation": "appnGroupSttusListApi",
                "presentn_year": "202405"
            }),
        );
        assert!(!is_tool_error(&r3));

        let r4 = session.call_tool(
            "egroup_join_dart",
            json!({
                "ftc_path": "inputs/affi.xml",
                "dart_path": "inputs/companies.json"
            }),
        );
        assert!(!is_tool_error(&r4));

        let r5 = session.call_tool(
            "egroup_lookup_opendart",
            json!({
                "mode": "company",
                "corp_code": "00000001"
            }),
        );
        assert!(!is_tool_error(&r5));

        let (status, stdout_lines, _stderr) = session.finish(&[dummy_ftc, dummy_dart]);
        assert!(status.success());
        assert_eq!(stdout_lines.len(), 7);
    }
}

#[test]
fn mcp_protocol_2025_11_25_handshake_vs_2026_07_28_sep2567_inline_lifecycle() {
    let ws = TempDir::new().expect("temp workspace");

    // 1. Legacy initialize requesting 2025-11-25 echoes 2025-11-25.
    let mut s_2025 = McpSession::spawn(ws.path(), &[]);
    let init_2025 = s_2025.initialize_and_confirm();
    assert_eq!(
        init_2025["result"]["protocolVersion"].as_str(),
        Some("2025-11-25")
    );
    let (st_2025, _, _) = s_2025.finish(&[]);
    assert!(st_2025.success());

    // 2. Legacy initialize requesting 2026-07-28 negotiates down to 2025-11-25
    //    because MCP 2026-07-28 (SEP-2567 NO_INITIALIZE) replaced initialize with
    //    discover + per-request _meta.
    let mut s_fallback = McpSession::spawn(ws.path(), &[]);
    let init_fallback = s_fallback.request(
        "initialize",
        Some(json!({
            "protocolVersion": "2026-07-28",
            "capabilities": {},
            "clientInfo": { "name": "sep2567-handshake-probe", "version": "1.0" }
        })),
    );
    assert_eq!(
        init_fallback["result"]["protocolVersion"].as_str(),
        Some("2025-11-25")
    );
    let (st_fb, _, _) = s_fallback.finish(&[]);
    assert!(st_fb.success());

    // 3. Handshake-less 2026-07-28 session via server/discover + per-request _meta succeeds natively.
    let meta_2026 = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "sep2567-inline-probe", "version": "1.0" }
    });
    let mut s_2026 = McpSession::spawn(ws.path(), &[]);
    let disc = s_2026.request("server/discover", Some(json!({ "_meta": meta_2026 })));
    let supported: Vec<&str> = disc["result"]["supportedVersions"]
        .as_array()
        .expect("supportedVersions array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        supported.contains(&"2026-07-28") && supported.contains(&"2025-11-25"),
        "expected 2026-07-28 and 2025-11-25 in supportedVersions, got {supported:?}"
    );
    let tools_2026 = s_2026.request("tools/list", Some(json!({ "_meta": meta_2026 })));
    assert_eq!(
        tools_2026["result"]["tools"].as_array().map(Vec::len),
        Some(5)
    );
    let call_2026 = s_2026.request(
        "tools/call",
        Some(json!({
            "_meta": meta_2026,
            "name": "egroup_list_operations",
            "arguments": {}
        })),
    );
    assert_eq!(
        call_2026["result"]["structuredContent"]["count"].as_u64(),
        Some(16)
    );
    let (st_2026, _, _) = s_2026.finish(&[]);
    assert!(st_2026.success());
}
