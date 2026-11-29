use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::thread::JoinHandle;
use tempfile::TempDir;

pub const ALL_CLEARED_ENV_VARS: &[&str] = &[
    "EGROUP_API_KEY",
    "DATA_GO_KR_API_KEY",
    "DART_API_KEY",
    "OPENDART_API_KEY",
    "EGROUP_CACHE_DIR",
    "EGROUP_TEST_FTC_BASE_URL",
    "EGROUP_TEST_OPENDART_BASE_URL",
    "RUST_LOG",
];

pub const DUMMY_FTC_KEY: &str = "SYNTHETIC_DUMMY_KEY_DO_NOT_USE";
#[cfg(feature = "test-loopback")]
pub const DUMMY_FTC_FALLBACK: &str = "SYNTHETIC_FALLBACK_KEY_0002";
#[cfg(feature = "test-loopback")]
pub const DUMMY_FTC_SPECIAL: &str = "SYNTHETIC+KEY/TEST=01";
#[cfg(feature = "test-loopback")]
pub const DUMMY_FTC_PCT: &str = "SYNTHETIC%5FDUMMY%5FKEY%5FDO%5FNOT%5FUSE";
#[cfg(feature = "test-loopback")]
pub const DUMMY_FTC_SPECIAL_PCT: &str = "SYNTHETIC%2BKEY%2FTEST%3D01";
#[cfg(feature = "test-loopback")]
pub const DUMMY_DART_KEY: &str = "SYNTHETIC_DART_KEY_DO_NOT_USE_0000000000";
#[cfg(feature = "test-loopback")]
pub const DUMMY_DART_FALLBACK: &str = "SYNTHETIC_DART_FALLBACK_KEY_000000000001";

#[cfg(feature = "test-loopback")]
pub fn all_dummy_secrets() -> &'static [&'static str] {
    &[
        DUMMY_FTC_KEY,
        DUMMY_FTC_FALLBACK,
        DUMMY_FTC_SPECIAL,
        DUMMY_FTC_PCT,
        DUMMY_FTC_SPECIAL_PCT,
        DUMMY_DART_KEY,
        DUMMY_DART_FALLBACK,
    ]
}

pub fn isolated_workspace() -> TempDir {
    TempDir::new().expect("create isolated temp workspace")
}

pub fn fixtures_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("e2e")
}

pub fn read_fixture_bytes(rel: &str) -> Vec<u8> {
    let path = fixtures_root().join(rel);
    std::fs::read(&path)
        .unwrap_or_else(|err| panic!("failed to read fixture {}: {err}", path.display()))
}

pub fn stage_fixture(workspace_root: &Path, fixture_rel: &str, dest_rel: &str) -> PathBuf {
    let bytes = read_fixture_bytes(fixture_rel);
    let dest = workspace_root.join(dest_rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).expect("create staged fixture parent");
    }
    std::fs::write(&dest, bytes).expect("write staged fixture");
    dest
}

pub fn stage_corpcode_xml_from_zip(
    workspace_root: &Path,
    zip_fixture_rel: &str,
    dest_rel: &str,
) -> PathBuf {
    let zip_bytes = read_fixture_bytes(zip_fixture_rel);
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).expect("open corpCode zip fixture");
    let mut file = archive
        .by_name("CORPCODE.xml")
        .expect("CORPCODE.xml inside zip fixture");
    let mut xml_bytes = Vec::new();
    file.read_to_end(&mut xml_bytes)
        .expect("read CORPCODE.xml bytes");
    let dest = workspace_root.join(dest_rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).expect("create staged dir");
    }
    std::fs::write(&dest, xml_bytes).expect("write staged CORPCODE.xml");
    dest
}

pub fn run_cli(workspace_root: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
    cmd.current_dir(workspace_root).args(args);
    for var in ALL_CLEARED_ENV_VARS {
        cmd.env_remove(var);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("execute korea-egroup-mcp binary")
}

pub fn assert_zero_secret_leaks_text(haystack: &str, stream_name: &str, secrets: &[&str]) {
    let lower_haystack = haystack.to_ascii_lowercase();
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
                !lower_haystack.contains(&pct_lower),
                "lowercase percent-encoded secret '{pct_lower}' leaked in {stream_name}: {haystack}"
            );
        }
    }
}

pub fn assert_zero_secret_leaks_output(output: &Output, secrets: &[&str]) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_zero_secret_leaks_text(&stdout, "stdout", secrets);
    assert_zero_secret_leaks_text(&stderr, "stderr", secrets);
}

pub fn assert_valid_jsonrpc_line(line: &str) -> Value {
    let val: Value = serde_json::from_str(line)
        .unwrap_or_else(|err| panic!("non-JSON line emitted on stdout: {err}; line={line:?}"));
    assert_eq!(
        val.get("jsonrpc").and_then(Value::as_str),
        Some("2.0"),
        "stdout JSON line missing jsonrpc=\"2.0\": {line}"
    );
    val
}

pub struct McpSession {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout_reader: BufReader<ChildStdout>,
    stderr_handle: Option<JoinHandle<String>>,
    stdout_lines: Vec<String>,
    next_id: i64,
}

impl McpSession {
    pub fn spawn(workspace_root: &Path, envs: &[(&str, &str)]) -> Self {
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

    pub fn send_raw_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin still open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .expect("write raw line to MCP stdin");
    }

    pub fn send_notification(&mut self, method: &str, params: Option<Value>) {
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

    pub fn request(&mut self, method: &str, params: Option<Value>) -> Value {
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

        self.read_until_id(id, method)
    }

    pub fn request_with_id(&mut self, id: i64, method: &str, params: Option<Value>) -> Value {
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

        self.read_until_id(id, method)
    }

    fn read_until_id(&mut self, id: i64, method: &str) -> Value {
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

    pub fn initialize_and_confirm(&mut self) -> Value {
        let init_resp = self.request(
            "initialize",
            Some(json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {
                    "name": "korea-egroup-mcp-e2e-suite",
                    "version": "0.1.0"
                }
            })),
        );
        self.send_notification("notifications/initialized", None);
        init_resp
    }

    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request(
            "tools/call",
            Some(json!({
                "name": name,
                "arguments": arguments,
            })),
        )
    }

    pub fn finish(mut self, secrets: &[&str]) -> (ExitStatus, Vec<String>, String) {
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

pub fn tool_result_json(resp: &Value) -> Value {
    let result = resp
        .get("result")
        .unwrap_or_else(|| panic!("expected JSON-RPC result, got: {resp}"));
    assert_ne!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "expected isError != true, got: {resp}"
    );
    if let Some(structured) = result.get("structuredContent") {
        return structured.clone();
    }
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("expected result.content[0].text string, got: {resp}"));
    serde_json::from_str(text)
        .unwrap_or_else(|err| panic!("expected JSON inside tool text content: {err}; text={text}"))
}

#[cfg(feature = "test-loopback")]
pub fn tool_error_payload(resp: &Value) -> Value {
    let result = resp
        .get("result")
        .unwrap_or_else(|| panic!("expected JSON-RPC result with isError=true, got: {resp}"));
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "expected isError=true, got: {resp}"
    );
    if let Some(structured) = result.get("structuredContent") {
        return structured.clone();
    }
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("expected error text content, got: {resp}"));
    serde_json::from_str(text).unwrap_or_else(|_| json!({ "error": text }))
}

#[cfg(feature = "test-loopback")]
pub mod loopback {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[derive(Debug, Clone)]
    pub struct RecordedRequest {
        pub method: String,
        pub path: String,
        pub raw_query: String,
        pub query_params: Vec<(String, String)>,
        pub headers: Vec<(String, String)>,
        pub received_at: Instant,
    }

    #[derive(Debug, Clone)]
    pub struct MockResponse {
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl MockResponse {
        pub fn xml(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![(
                    "Content-Type".into(),
                    "application/xml; charset=utf-8".into(),
                )],
                body,
            }
        }

        pub fn xml_euc_kr(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![(
                    "Content-Type".into(),
                    "application/xml; charset=EUC-KR".into(),
                )],
                body,
            }
        }

        pub fn xml_status(status: u16, body: Vec<u8>) -> Self {
            Self {
                status,
                headers: vec![(
                    "Content-Type".into(),
                    "application/xml; charset=utf-8".into(),
                )],
                body,
            }
        }

        pub fn html(status: u16, body: Vec<u8>) -> Self {
            Self {
                status,
                headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
                body,
            }
        }

        pub fn text_status(status: u16, body: Vec<u8>) -> Self {
            Self {
                status,
                headers: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
                body,
            }
        }

        pub fn json(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![(
                    "Content-Type".into(),
                    "application/json; charset=utf-8".into(),
                )],
                body,
            }
        }

        pub fn zip(body: Vec<u8>) -> Self {
            Self {
                status: 200,
                headers: vec![("Content-Type".into(), "application/zip".into())],
                body,
            }
        }

        pub fn redirect(status: u16, location: String) -> Self {
            Self {
                status,
                headers: vec![("Location".into(), location)],
                body: Vec::new(),
            }
        }
    }

    pub struct MockServer {
        pub base_url: String,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
        shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
        handle: Option<JoinHandle<()>>,
    }

    impl MockServer {
        pub fn start<F>(handler: F) -> Self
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
                    .expect("mock tokio runtime");
                rt.block_on(async move {
                    let listener = TcpListener::bind("127.0.0.1:0")
                        .await
                        .expect("bind loopback listener");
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
                                        if n == 0 {
                                            break;
                                        }
                                        buf.extend_from_slice(&chunk[..n]);
                                        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 65536 {
                                            break;
                                        }
                                    }
                                    let req_text = String::from_utf8_lossy(&buf);
                                    let mut lines = req_text.lines();
                                    let first_line = lines.next().unwrap_or("");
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
                                    let mut headers = Vec::new();
                                    for hline in lines {
                                        let trimmed = hline.trim();
                                        if trimmed.is_empty() {
                                            break;
                                        }
                                        if let Some((k, v)) = trimmed.split_once(':') {
                                            headers.push((k.trim().to_string(), v.trim().to_string()));
                                        }
                                    }

                                    let recorded = RecordedRequest {
                                        method,
                                        path,
                                        raw_query,
                                        query_params,
                                        headers,
                                        received_at: Instant::now(),
                                    };
                                    req_log.lock().unwrap().push(recorded.clone());

                                    let resp = h(&recorded);
                                    let reason = match resp.status {
                                        200 => "OK",
                                        301 => "Moved Permanently",
                                        302 => "Found",
                                        307 => "Temporary Redirect",
                                        308 => "Permanent Redirect",
                                        400 => "Bad Request",
                                        401 => "Unauthorized",
                                        403 => "Forbidden",
                                        404 => "Not Found",
                                        500 => "Internal Server Error",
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

        pub fn start_sequence(responses: Vec<MockResponse>) -> Self {
            let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
            Self::start(move |_| {
                queue.lock().unwrap().pop_front().unwrap_or_else(|| {
                    MockResponse::text_status(500, b"unexpected extra request".to_vec())
                })
            })
        }

        pub fn recorded(&self) -> Vec<RecordedRequest> {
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

    pub fn bind_closed_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("ephemeral bind");
        let port = listener.local_addr().expect("local addr").port();
        drop(listener);
        port
    }

    pub fn query_param<'a>(req: &'a RecordedRequest, key: &str) -> Option<&'a str> {
        req.query_params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn sha256_hex(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest = hasher.finalize();
        let mut out = String::with_capacity(digest.len() * 2);
        for b in digest {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }

    pub fn collect_files_recursive(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if !dir.exists() {
            return out;
        }
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.is_dir() {
                out.extend(collect_files_recursive(&path));
            } else {
                out.push(path);
            }
        }
        out
    }

    pub fn read_manifest_lines(cache_dir: &Path) -> Vec<Value> {
        let manifest_path = cache_dir.join("manifest.jsonl");
        let raw = std::fs::read_to_string(&manifest_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", manifest_path.display()));
        assert_zero_secret_leaks_text(&raw, "manifest.jsonl", all_dummy_secrets());
        raw.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                serde_json::from_str::<Value>(l)
                    .unwrap_or_else(|e| panic!("invalid manifest jsonl line: {e}; line={l}"))
            })
            .collect()
    }
}
