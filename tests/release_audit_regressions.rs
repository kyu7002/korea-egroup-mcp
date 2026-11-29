use korea_egroup_mcp::{
    EgroupError, HttpResponsePayload, OperationId, XmlParseLimits, ZipLimits,
    decode_xml_bytes_strict, parse_corp_code_xml, parse_corp_code_zip_bytes,
    parse_ftc_records_bytes, parse_ftc_response,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread::JoinHandle;
use tempfile::TempDir;
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

const CLEARED_ENV_VARS: &[&str] = &[
    "EGROUP_API_KEY",
    "DATA_GO_KR_API_KEY",
    "DART_API_KEY",
    "OPENDART_API_KEY",
    "EGROUP_CACHE_DIR",
    "EGROUP_TEST_FTC_BASE_URL",
    "EGROUP_TEST_OPENDART_BASE_URL",
    "RUST_LOG",
];

fn encode_utf16_bytes(text: &str, big_endian: bool, with_bom: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if with_bom {
        if big_endian {
            out.extend_from_slice(&[0xFE, 0xFF]);
        } else {
            out.extend_from_slice(&[0xFF, 0xFE]);
        }
    }
    for unit in text.encode_utf16() {
        let bytes = if big_endian {
            unit.to_be_bytes()
        } else {
            unit.to_le_bytes()
        };
        out.extend_from_slice(&bytes);
    }
    out
}

fn build_zip_single(name: &str, content: &[u8], method: CompressionMethod) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut writer = ZipWriter::new(Cursor::new(&mut buf));
        let options = SimpleFileOptions::default().compression_method(method);
        writer.start_file(name, options).expect("start_file");
        writer.write_all(content).expect("write_all");
        writer.finish().expect("finish zip");
    }
    buf
}

fn run_cli_cmd(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
    cmd.args(args).current_dir(cwd);
    for k in CLEARED_ENV_VARS {
        cmd.env_remove(k);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("execute korea-egroup-mcp CLI")
}

struct RawMcpClient {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr_thread: Option<JoinHandle<Vec<u8>>>,
    raw_stdout_bytes: Vec<u8>,
    next_id: i64,
}

impl RawMcpClient {
    fn spawn(cwd: &Path, envs: &[(&str, &str)]) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
        cmd.arg("mcp")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for k in CLEARED_ENV_VARS {
            cmd.env_remove(k);
        }
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("spawn korea-egroup-mcp mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let mut stderr = child.stderr.take().expect("stderr");
        let stderr_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        });
        Self {
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
            stderr_thread: Some(stderr_thread),
            raw_stdout_bytes: Vec::new(),
            next_id: 1,
        }
    }

    fn request(&mut self, method: &str, params: Option<Value>) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
        });
        if let Some(p) = params {
            msg.as_object_mut().unwrap().insert("params".to_string(), p);
        }
        let line = serde_json::to_string(&msg).expect("serialize request");
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .expect("write request");

        loop {
            let mut raw_line = Vec::new();
            let n = self
                .stdout
                .read_until(b'\n', &mut raw_line)
                .expect("read stdout line");
            assert!(n > 0, "unexpected EOF waiting for response to {method}");
            assert!(
                !raw_line.starts_with(&[0xEF, 0xBB, 0xBF]),
                "MCP stdout line must never start with a UTF-8 BOM"
            );
            self.raw_stdout_bytes.extend_from_slice(&raw_line);
            let text = std::str::from_utf8(&raw_line).expect("MCP stdout must be valid UTF-8");
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parsed: Value = serde_json::from_str(trimmed).expect("valid JSON-RPC line");
            assert_eq!(parsed["jsonrpc"], "2.0");
            if parsed.get("id").and_then(Value::as_i64) == Some(id) {
                return parsed;
            }
        }
    }

    fn notify(&mut self, method: &str, params: Option<Value>) {
        let mut msg = json!({
            "jsonrpc": "2.0",
            "method": method,
        });
        if let Some(p) = params {
            msg.as_object_mut().unwrap().insert("params".to_string(), p);
        }
        let line = serde_json::to_string(&msg).expect("serialize notification");
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .expect("write notification");
    }

    fn finish(mut self) -> (std::process::ExitStatus, Vec<u8>, String) {
        drop(self.stdin.take());
        let mut rest = Vec::new();
        let _ = self.stdout.read_to_end(&mut rest);
        self.raw_stdout_bytes.extend_from_slice(&rest);
        let status = self.child.wait().expect("wait mcp process");
        let stderr_bytes = self
            .stderr_thread
            .take()
            .expect("stderr thread")
            .join()
            .expect("join stderr");
        let stderr_text = String::from_utf8(stderr_bytes).expect("stderr must be UTF-8");
        assert!(
            !self.raw_stdout_bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "MCP stdout stream must never begin with UTF-8 BOM"
        );
        (status, self.raw_stdout_bytes, stderr_text)
    }
}

#[test]
fn audit_strict_xml_encoding_conflicts_and_cli_api_opendart_parity() {
    let spec = OperationId::AppnGroupSttusList.spec();
    let limits = XmlParseLimits::default();

    // 1. UTF-8 BOM + conflicting XML declaration encoding="EUC-KR" on UTF-8 Hangul bytes.
    // Previously, 6-byte UTF-8 Hangul ("합성") decoded silently as valid 2-byte CP949 mojibake.
    let utf8_xml_claiming_euckr = concat!(
        "<?xml version=\"1.0\" encoding=\"EUC-KR\"?>",
        "<appnGroupSttusList><resultCode>00</resultCode><resultMsg>OK</resultMsg>",
        "<numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>",
        "<appnGroupSttus><unityGrupNm>합성그룹</unityGrupNm><unityGrupCode>K9000001</unityGrupCode></appnGroupSttus>",
        "</appnGroupSttusList>"
    );
    let mut bom_conflict_ftc = vec![0xEF, 0xBB, 0xBF];
    bom_conflict_ftc.extend_from_slice(utf8_xml_claiming_euckr.as_bytes());

    let mut bom_conflict_dart = vec![0xEF, 0xBB, 0xBF];
    bom_conflict_dart.extend_from_slice(
        concat!(
            "<?xml version=\"1.0\" encoding=\"EUC-KR\"?>",
            "<result><list><corp_code>00000001</corp_code><corp_name>합성그룹</corp_name></list></result>"
        )
        .as_bytes(),
    );

    assert!(matches!(
        parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: None,
                body: bom_conflict_ftc.clone(),
            },
            spec,
            &limits,
        ),
        Err(EgroupError::XmlParse(_))
    ));
    assert!(matches!(
        parse_ftc_records_bytes(&bom_conflict_ftc, Some(spec)),
        Err(EgroupError::XmlParse(_))
    ));
    assert!(matches!(
        parse_corp_code_xml(&bom_conflict_dart),
        Err(EgroupError::XmlParse(_))
    ));
    assert!(matches!(
        parse_corp_code_zip_bytes(&bom_conflict_dart, ZipLimits::default()),
        Err(EgroupError::XmlParse(_))
    ));

    // 2. UTF-8 BOM + conflicting HTTP Content-Type charset=EUC-KR rejected
    let mut valid_bom_utf8 = vec![0xEF, 0xBB, 0xBF];
    valid_bom_utf8.extend_from_slice(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<appnGroupSttusList><resultCode>00</resultCode><resultMsg>OK</resultMsg>",
            "<numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>",
            "<appnGroupSttus><unityGrupNm>합성그룹</unityGrupNm></appnGroupSttus></appnGroupSttusList>"
        )
        .as_bytes(),
    );
    assert!(matches!(
        parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: Some("application/xml; charset=EUC-KR".to_string()),
                body: valid_bom_utf8,
            },
            spec,
            &limits,
        ),
        Err(EgroupError::XmlParse(_))
    ));

    // 3. UTF-16LE & UTF-16BE with BOM: complex Hangul double-batchim + CJK succeeds identically,
    // while contradictory declarations, BOM-less UTF-16, odd byte length, and UTF-32 BOM fail identically.
    for (is_be, exact_label, wrong_label) in [
        (false, "UTF-16LE", "UTF-16BE"),
        (true, "UTF-16BE", "UTF-16LE"),
    ] {
        for decl_label in ["UTF-16", exact_label] {
            let ftc_doc = format!(
                "<?xml version=\"1.0\" encoding=\"{decl_label}\"?><appnGroupSttusList><resultCode>00</resultCode><resultMsg>OK</resultMsg><numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount><appnGroupSttus><unityGrupNm>값어치·삶과몫그룹(株)</unityGrupNm><unityGrupCode>K9000001</unityGrupCode></appnGroupSttus></appnGroupSttusList>"
            );
            let bytes = encode_utf16_bytes(&ftc_doc, is_be, true);
            let api_page = parse_ftc_response(
                &HttpResponsePayload {
                    status: 200,
                    content_type: Some(format!("application/xml; charset={decl_label}")),
                    body: bytes.clone(),
                },
                spec,
                &limits,
            )
            .expect("valid UTF-16 BOM FTC API parse");
            let cli_items = parse_ftc_records_bytes(&bytes, None).expect("valid UTF-16 BOM CLI");
            assert_eq!(api_page.items, cli_items);
            assert_eq!(api_page.items[0]["unityGrupNm"], "값어치·삶과몫그룹(株)");

            let dart_doc = format!(
                "<?xml version=\"1.0\" encoding=\"{decl_label}\"?><result><list><corp_code>00000001</corp_code><corp_name>값어치·삶과몫그룹(株)</corp_name></list></result>"
            );
            let dart_bytes = encode_utf16_bytes(&dart_doc, is_be, true);
            let corp_entries = parse_corp_code_xml(&dart_bytes).expect("valid UTF-16 CORPCODE.xml");
            assert_eq!(corp_entries[0].corp_name, "값어치·삶과몫그룹(株)");
        }

        // Contradictory endianness label rejected
        let wrong_doc = format!(
            "<?xml version=\"1.0\" encoding=\"{wrong_label}\"?><appnGroupSttusList><resultCode>00</resultCode></appnGroupSttusList>"
        );
        let wrong_bytes = encode_utf16_bytes(&wrong_doc, is_be, true);
        assert!(matches!(
            parse_ftc_response(
                &HttpResponsePayload {
                    status: 200,
                    content_type: None,
                    body: wrong_bytes.clone(),
                },
                spec,
                &limits,
            ),
            Err(EgroupError::XmlParse(_))
        ));
        assert!(matches!(
            parse_ftc_records_bytes(&wrong_bytes, Some(spec)),
            Err(EgroupError::XmlParse(_))
        ));

        // BOM-less UTF-16 rejected identically across API, CLI, and DART
        let bomless_doc =
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?><result><status>000</status></result>";
        let bomless_bytes = encode_utf16_bytes(bomless_doc, is_be, false);
        assert!(matches!(
            parse_ftc_response(
                &HttpResponsePayload {
                    status: 200,
                    content_type: None,
                    body: bomless_bytes.clone(),
                },
                spec,
                &limits,
            ),
            Err(EgroupError::XmlParse(_))
        ));
        assert!(matches!(
            parse_ftc_records_bytes(&bomless_bytes, Some(spec)),
            Err(EgroupError::XmlParse(_))
        ));
        assert!(matches!(
            parse_corp_code_xml(&bomless_bytes),
            Err(EgroupError::XmlParse(_))
        ));

        // Truncated odd-length UTF-16 rejected
        let mut odd_bytes = encode_utf16_bytes("<result/>", is_be, true);
        odd_bytes.push(0x41);
        assert!(matches!(
            decode_xml_bytes_strict(&odd_bytes, None),
            Err(EgroupError::XmlParse(_))
        ));
    }

    // 4. UTF-32 BOMs rejected (not misidentified as UTF-16LE or UTF-8)
    for utf32_bom in [
        [0x00, 0x00, 0xFE, 0xFF, 0x00, 0x00, 0x00, b'<'],
        [0xFF, 0xFE, 0x00, 0x00, b'<', 0x00, 0x00, 0x00],
    ] {
        assert!(matches!(
            parse_ftc_records_bytes(&utf32_bom, Some(spec)),
            Err(EgroupError::XmlParse(_))
        ));
        assert!(matches!(
            parse_corp_code_xml(&utf32_bom),
            Err(EgroupError::XmlParse(_))
        ));
    }

    // 5. Malformed / unsupported XML encoding declarations and Content-Type conflicts rejected
    for bad_xml in [
        b"<?xml version=\"1.0\" encoding=\"\"?><appnGroupSttusList/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=EUC-KR?><appnGroupSttusList/>".as_slice(),
        b"<?xml version=\"1.0\" ENCODING=\"UTF-8\"?><appnGroupSttusList/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=\"BOGUS-999\"?><appnGroupSttusList/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><appnGroupSttusList/>".as_slice(),
        b"<?xml version=\"1.0\" encoding=\"hz-gb-2312\"?><appnGroupSttusList/>".as_slice(),
    ] {
        assert!(
            matches!(
                parse_ftc_records_bytes(bad_xml, Some(spec)),
                Err(EgroupError::XmlParse(_))
            ),
            "CLI must reject malformed/unsupported XML decl: {:?}",
            String::from_utf8_lossy(bad_xml)
        );
        assert!(
            matches!(
                parse_ftc_response(
                    &HttpResponsePayload {
                        status: 200,
                        content_type: None,
                        body: bad_xml.to_vec(),
                    },
                    spec,
                    &limits,
                ),
                Err(EgroupError::XmlParse(_))
            ),
            "API must reject malformed/unsupported XML decl"
        );
    }

    // Content-Type charset=EUC-KR vs XML encoding="UTF-8" conflict rejected (prevents mojibake)
    let utf8_hangul_xml = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<appnGroupSttusList><resultCode>00</resultCode><resultMsg>OK</resultMsg>",
        "<numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>",
        "<appnGroupSttus><unityGrupNm>합성그룹</unityGrupNm></appnGroupSttus></appnGroupSttusList>"
    );
    assert!(matches!(
        parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: Some("application/xml; charset=EUC-KR".to_string()),
                body: utf8_hangul_xml.as_bytes().to_vec(),
            },
            spec,
            &limits,
        ),
        Err(EgroupError::XmlParse(_))
    ));

    // Explicit CP949 / MS949 XML declaration labels (omitted by WHATWG Encoding::for_label)
    // decode extended Hangul syllables ("뷁쉥휶값") identically across API, CLI, and DART.
    for kr_label in ["CP949", "MS949", "EUC-KR", "windows-949"] {
        let raw_kr_xml = format!(
            "<?xml version=\"1.0\" encoding=\"{kr_label}\"?><appnGroupSttusList><resultCode>00</resultCode><resultMsg>OK</resultMsg><numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount><appnGroupSttus><unityGrupNm>뷁쉥휶값그룹</unityGrupNm></appnGroupSttus></appnGroupSttusList>"
        );
        let (encoded_kr, _, had_unmappable) = encoding_rs::EUC_KR.encode(&raw_kr_xml);
        assert!(!had_unmappable);
        let api_kr = parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: Some("application/xml; charset=CP949".to_string()),
                body: encoded_kr.as_ref().to_vec(),
            },
            spec,
            &limits,
        )
        .expect("CP949/MS949 API decode");
        let cli_kr =
            parse_ftc_records_bytes(encoded_kr.as_ref(), None).expect("CP949/MS949 CLI decode");
        assert_eq!(api_kr.items, cli_kr);
        assert_eq!(api_kr.items[0]["unityGrupNm"], "뷁쉥휶값그룹");
    }

    // Unlabeled raw CP949 bytes (no BOM, no XML encoding, no Content-Type charset) never guessed
    let (cp949_unlabeled, _, _) = encoding_rs::EUC_KR.encode(
        "<appnGroupSttusList><resultCode>00</resultCode><appnGroupSttus><unityGrupNm>합성그룹</unityGrupNm></appnGroupSttus></appnGroupSttusList>",
    );
    assert!(matches!(
        parse_ftc_response(
            &HttpResponsePayload {
                status: 200,
                content_type: None,
                body: cp949_unlabeled.as_ref().to_vec(),
            },
            spec,
            &limits,
        ),
        Err(EgroupError::XmlParse(_))
    ));
    assert!(matches!(
        parse_ftc_records_bytes(cp949_unlabeled.as_ref(), Some(spec)),
        Err(EgroupError::XmlParse(_))
    ));
}

#[test]
fn audit_utf8_no_bom_outputs_csv_bom_option_and_unicode_paths() {
    let ws = TempDir::new().expect("tempdir");

    // Unicode nested directories (Hangul double-batchim + spaces + parentheses + CJK)
    let in_dir = ws
        .path()
        .join("데이터 검증 폴더")
        .join("값어치 계열사 (合成)");
    let out_dir = ws.path().join("결과 출력 폴더").join("리포트 모음");
    std::fs::create_dir_all(&in_dir).expect("create unicode input dir");

    let ftc_rel = "데이터 검증 폴더/값어치 계열사 (合成)/공정위_계열사_목록.xml";
    let dart_rel = "데이터 검증 폴더/값어치 계열사 (合成)/다트_기업개황.json";
    let json_out_rel = "결과 출력 폴더/리포트 모음/조인결과.json";
    let jsonl_out_rel = "결과 출력 폴더/리포트 모음/조인결과.jsonl";
    let csv_default_rel = "결과 출력 폴더/리포트 모음/조인결과_기본.csv";
    let csv_excel_rel = "결과 출력 폴더/리포트 모음/조인결과_엑셀.csv";

    std::fs::write(
        ws.path().join(ftc_rel),
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<affiliationCompSttusList><resultCode>00</resultCode><resultMsg>OK</resultMsg>",
            "<numOfRows>10</numOfRows><pageNo>1</pageNo><totalCount>1</totalCount>",
            "<affiliationCompSttus>",
            "<unityGrupNm>값어치합성집단</unityGrupNm>",
            "<entrprsNm>(주)값어치홀딩스</entrprsNm>",
            "<jurirno>110111-0000999</jurirno>",
            "<bizrno>123-45-67890</bizrno>",
            "</affiliationCompSttus></affiliationCompSttusList>"
        ),
    )
    .expect("write unicode ftc xml");

    std::fs::write(
        ws.path().join(dart_rel),
        serde_json::to_vec_pretty(&json!({
            "companies": [{
                "status": "000",
                "message": "정상",
                "corp_code": "00990001",
                "corp_name": "주식회사 값어치홀딩스",
                "jurir_no": "1101110000999",
                "bizr_no": "1234567890",
                "stock_code": "005999"
            }]
        }))
        .unwrap(),
    )
    .expect("write unicode dart json");

    // 1. JSON, JSONL, and default CSV outputs are strictly UTF-8 without BOM
    for (fmt, out_rel) in [
        ("json", json_out_rel),
        ("jsonl", jsonl_out_rel),
        ("csv", csv_default_rel),
    ] {
        let out = run_cli_cmd(
            ws.path(),
            &[
                "join-dart",
                "--ftc-input",
                ftc_rel,
                "--dart-input",
                dart_rel,
                "--format",
                fmt,
                "--output",
                out_rel,
            ],
            &[],
        );
        assert!(
            out.status.success(),
            "join-dart {fmt} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let written = std::fs::read(ws.path().join(out_rel)).expect("read output file");
        assert!(
            !written.starts_with(&[0xEF, 0xBB, 0xBF]),
            "{fmt} output must NOT start with UTF-8 BOM"
        );
        let text = std::str::from_utf8(&written).expect("valid UTF-8");
        assert!(text.contains("값어치홀딩스"));
    }

    // 2. --format csv --csv-bom prepends EF BB BF for Excel compatibility
    let bom_out = run_cli_cmd(
        ws.path(),
        &[
            "join-dart",
            "--ftc-input",
            ftc_rel,
            "--dart-input",
            dart_rel,
            "--format",
            "csv",
            "--csv-bom",
            "--output",
            csv_excel_rel,
        ],
        &[],
    );
    assert!(
        bom_out.status.success(),
        "csv --csv-bom failed: {}",
        String::from_utf8_lossy(&bom_out.stderr)
    );
    let excel_bytes = std::fs::read(ws.path().join(csv_excel_rel)).expect("read excel csv");
    assert!(
        excel_bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        "Excel --csv-bom output must start with UTF-8 BOM (EF BB BF)"
    );
    let excel_str = std::str::from_utf8(&excel_bytes[3..]).expect("valid UTF-8 after BOM");
    assert!(excel_str.contains("값어치홀딩스"));

    // 3. --csv-bom with json or jsonl is strictly rejected pre-flight
    for bad_fmt in ["json", "jsonl"] {
        let bad = run_cli_cmd(
            ws.path(),
            &["operations", "--format", bad_fmt, "--csv-bom"],
            &[],
        );
        assert!(
            !bad.status.success(),
            "--csv-bom must be rejected for --format {bad_fmt}"
        );
        let stderr = String::from_utf8_lossy(&bad.stderr);
        assert!(stderr.contains("csv_bom"), "unexpected stderr: {stderr}");
    }

    let _ = out_dir;
}

#[test]
fn audit_zip_adversarial_cloaking_header_mismatch_unlisted_lfh_and_duplicate_extra_fields() {
    let valid_xml = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<result><list><corp_code>00000001</corp_code><corp_name>(주)합성검증</corp_name></list></result>"
    );
    let baseline_zip = build_zip_single(
        "CORPCODE.xml",
        valid_xml.as_bytes(),
        CompressionMethod::Deflated,
    );
    assert_eq!(
        parse_corp_code_zip_bytes(&baseline_zip, ZipLimits::default())
            .expect("baseline valid zip")
            .len(),
        1
    );

    // 1. Trailing multi-disk EOCD cloaking (zip 9.8.2 PR #1350 vector):
    // Append a trailing 22-byte EOCD with disk_number = 1 after a valid single-disk EOCD.
    let mut cloaked_zip = baseline_zip.clone();
    cloaked_zip.extend_from_slice(b"PK\x05\x06");
    cloaked_zip.extend_from_slice(&1u16.to_le_bytes()); // disk_number = 1
    cloaked_zip.extend_from_slice(&0u16.to_le_bytes()); // disk_with_cd = 0
    cloaked_zip.extend_from_slice(&0u16.to_le_bytes()); // disk_entries = 0
    cloaked_zip.extend_from_slice(&1u16.to_le_bytes()); // total_entries = 1
    cloaked_zip.extend_from_slice(&0u32.to_le_bytes()); // cd_size
    cloaked_zip.extend_from_slice(&0u32.to_le_bytes()); // cd_offset
    cloaked_zip.extend_from_slice(&0u16.to_le_bytes()); // comment_len = 0
    let cloak_err = parse_corp_code_zip_bytes(&cloaked_zip, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(cloak_err, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for trailing multi-disk EOCD cloaking, got {cloak_err:?}"
    );

    // 2. LFH vs CDFH filename mismatch (CDFH says "CORPCODE.xml", LFH says "SPOOFED!.xml")
    let mut name_mismatch_zip = build_zip_single(
        "CORPCODE.xml",
        valid_xml.as_bytes(),
        CompressionMethod::Stored,
    );
    assert_eq!(&name_mismatch_zip[30..42], b"CORPCODE.xml");
    name_mismatch_zip[30..42].copy_from_slice(b"SPOOFED!.xml");
    let mismatch_err =
        parse_corp_code_zip_bytes(&name_mismatch_zip, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(mismatch_err, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for LFH/CDFH filename mismatch, got {mismatch_err:?}"
    );

    // 3. LFH vs CDFH uncompressed size mismatch (LFH claims 4 bytes while CDFH has real length)
    let mut size_mismatch_zip = baseline_zip.clone();
    size_mismatch_zip[22..26].copy_from_slice(&4u32.to_le_bytes());
    let size_mismatch_err =
        parse_corp_code_zip_bytes(&size_mismatch_zip, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(size_mismatch_err, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for LFH/CDFH size mismatch, got {size_mismatch_err:?}"
    );

    // 4. Unlisted hidden Local File Header (2 LFH blocks in archive, only 2nd listed in CDFH)
    let two_entry_zip = {
        let mut buf = Vec::new();
        {
            let mut writer = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer.start_file("HIDDEN01.xml", opts).unwrap();
            writer.write_all(b"<hidden/>").unwrap();
            writer.start_file("CORPCODE.xml", opts).unwrap();
            writer.write_all(valid_xml.as_bytes()).unwrap();
            writer.finish().unwrap();
        }
        buf
    };
    let eocd_pos = two_entry_zip.len() - 22;
    assert_eq!(&two_entry_zip[eocd_pos..eocd_pos + 4], b"PK\x05\x06");
    let cd_offset = u32::from_le_bytes(
        two_entry_zip[eocd_pos + 16..eocd_pos + 20]
            .try_into()
            .unwrap(),
    ) as usize;
    let first_cd_name_len = u16::from_le_bytes(
        two_entry_zip[cd_offset + 28..cd_offset + 30]
            .try_into()
            .unwrap(),
    ) as usize;
    let first_cd_extra_len = u16::from_le_bytes(
        two_entry_zip[cd_offset + 30..cd_offset + 32]
            .try_into()
            .unwrap(),
    ) as usize;
    let first_cd_comment_len = u16::from_le_bytes(
        two_entry_zip[cd_offset + 32..cd_offset + 34]
            .try_into()
            .unwrap(),
    ) as usize;
    let second_cd_offset =
        cd_offset + 46 + first_cd_name_len + first_cd_extra_len + first_cd_comment_len;
    let second_cd_slice = &two_entry_zip[second_cd_offset..eocd_pos];

    let mut unlisted_lfh_zip = Vec::new();
    unlisted_lfh_zip.extend_from_slice(&two_entry_zip[..cd_offset]); // both LFHs preserved!
    let new_cd_offset = unlisted_lfh_zip.len() as u32;
    let new_cd_size = second_cd_slice.len() as u32;
    unlisted_lfh_zip.extend_from_slice(second_cd_slice); // only 2nd CDFH ("CORPCODE.xml")!
    unlisted_lfh_zip.extend_from_slice(b"PK\x05\x06");
    unlisted_lfh_zip.extend_from_slice(&0u16.to_le_bytes());
    unlisted_lfh_zip.extend_from_slice(&0u16.to_le_bytes());
    unlisted_lfh_zip.extend_from_slice(&1u16.to_le_bytes());
    unlisted_lfh_zip.extend_from_slice(&1u16.to_le_bytes());
    unlisted_lfh_zip.extend_from_slice(&new_cd_size.to_le_bytes());
    unlisted_lfh_zip.extend_from_slice(&new_cd_offset.to_le_bytes());
    unlisted_lfh_zip.extend_from_slice(&0u16.to_le_bytes());

    let unlisted_err =
        parse_corp_code_zip_bytes(&unlisted_lfh_zip, ZipLimits::default()).unwrap_err();
    assert!(
        matches!(unlisted_err, EgroupError::ZipLimitExceeded { .. }),
        "expected ZipLimitExceeded for unlisted hidden LFH, got {unlisted_err:?}"
    );

    // 5. Duplicate critical extra fields (0x7075 UnicodePath, 0x0001 ZIP64, 0x9901 AES — zip 9.9.0 parity)
    for dup_tag in [0x7075u16, 0x0001u16, 0x9901u16] {
        let mut dup_extra = Vec::new();
        for _ in 0..2 {
            dup_extra.extend_from_slice(&dup_tag.to_le_bytes());
            dup_extra.extend_from_slice(&4u16.to_le_bytes());
            dup_extra.extend_from_slice(&[1, 2, 3, 4]);
        }
        let base_stored = build_zip_single(
            "CORPCODE.xml",
            valid_xml.as_bytes(),
            CompressionMethod::Stored,
        );
        let base_eocd = base_stored.len() - 22;
        let base_cd_off = u32::from_le_bytes(
            base_stored[base_eocd + 16..base_eocd + 20]
                .try_into()
                .unwrap(),
        ) as usize;
        let lfh_name_len = u16::from_le_bytes(base_stored[26..28].try_into().unwrap()) as usize;
        let lfh_extra_len = u16::from_le_bytes(base_stored[28..30].try_into().unwrap()) as usize;
        let lfh_header_end = 30 + lfh_name_len + lfh_extra_len;

        // Build archive splicing `dup_extra` into both LFH and CDFH with exact updated offsets
        let mut crafted = Vec::new();
        crafted.extend_from_slice(&base_stored[..28]);
        crafted.extend_from_slice(&((lfh_extra_len + dup_extra.len()) as u16).to_le_bytes());
        crafted.extend_from_slice(&base_stored[30..lfh_header_end]);
        crafted.extend_from_slice(&dup_extra);
        crafted.extend_from_slice(&base_stored[lfh_header_end..base_cd_off]);

        let new_cd_off = crafted.len() as u32;
        let cd_name_len = u16::from_le_bytes(
            base_stored[base_cd_off + 28..base_cd_off + 30]
                .try_into()
                .unwrap(),
        ) as usize;
        let cd_extra_len = u16::from_le_bytes(
            base_stored[base_cd_off + 30..base_cd_off + 32]
                .try_into()
                .unwrap(),
        ) as usize;
        let cd_comment_len = u16::from_le_bytes(
            base_stored[base_cd_off + 32..base_cd_off + 34]
                .try_into()
                .unwrap(),
        ) as usize;
        crafted.extend_from_slice(&base_stored[base_cd_off..base_cd_off + 30]);
        crafted.extend_from_slice(&((cd_extra_len + dup_extra.len()) as u16).to_le_bytes());
        crafted.extend_from_slice(
            &base_stored[base_cd_off + 32..base_cd_off + 46 + cd_name_len + cd_extra_len],
        );
        crafted.extend_from_slice(&dup_extra);
        crafted.extend_from_slice(
            &base_stored[base_cd_off + 46 + cd_name_len + cd_extra_len
                ..base_cd_off + 46 + cd_name_len + cd_extra_len + cd_comment_len],
        );
        let new_cd_size = (crafted.len() as u32) - new_cd_off;

        crafted.extend_from_slice(&base_stored[base_eocd..base_eocd + 12]);
        crafted.extend_from_slice(&new_cd_size.to_le_bytes());
        crafted.extend_from_slice(&new_cd_off.to_le_bytes());
        crafted.extend_from_slice(&0u16.to_le_bytes());

        let dup_err = parse_corp_code_zip_bytes(&crafted, ZipLimits::default()).unwrap_err();
        assert!(
            matches!(dup_err, EgroupError::ZipLimitExceeded { .. }),
            "expected ZipLimitExceeded for duplicate extra field 0x{dup_tag:04X}, got {dup_err:?}"
        );
    }
}

#[test]
fn audit_mcp_protocol_negotiation_2025_11_25_and_2026_07_28_and_strict_params() {
    let ws = TempDir::new().expect("tempdir");

    // Stage Unicode-path inputs for MCP tool verification
    let uni_dir = ws.path().join("한글 작업공간");
    std::fs::create_dir_all(&uni_dir).unwrap();
    std::fs::write(
        uni_dir.join("공정위.json"),
        serde_json::to_vec(&json!([{
            "entrprsNm": "(주)프로토콜검증",
            "jurirno": "110111-7777888"
        }]))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        uni_dir.join("다트.json"),
        serde_json::to_vec(&json!([{
            "status": "000",
            "corp_code": "00777888",
            "corp_name": "(주)프로토콜검증",
            "jurir_no": "1101117777888"
        }]))
        .unwrap(),
    )
    .unwrap();

    // 1. Legacy 2025-11-25 initialize handshake + strict parameter validation + camelCase preservation
    {
        let mut client = RawMcpClient::spawn(ws.path(), &[]);
        let init = client.request(
            "initialize",
            Some(json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "audit-2025-client", "version": "1.0.0" }
            })),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(init["result"]["serverInfo"]["name"], "korea-egroup-mcp");
        client.notify("notifications/initialized", None);

        // Forbidden credential arguments rejected without echoing secret value
        let secret_probe = "FORBIDDEN_ARG_SECRET_99887766";
        for forbidden_key in [
            "serviceKey",
            "api_key",
            "crtfc_key",
            "EGROUP_API_KEY",
            "DART_API_KEY",
        ] {
            let mut bad_args = serde_json::Map::new();
            bad_args.insert(
                forbidden_key.to_string(),
                Value::String(secret_probe.to_string()),
            );
            let resp = client.request(
                "tools/call",
                Some(json!({
                    "name": "egroup_list_operations",
                    "arguments": bad_args,
                })),
            );
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["structuredContent"]["error_kind"],
                "invalid_input"
            );
            let serialized = serde_json::to_string(&resp).unwrap();
            assert!(
                !serialized.contains(secret_probe),
                "forbidden credential value must never appear in error output"
            );
        }

        // Unknown/typo filter parameter rejected instead of silently ignored
        let typo_resp = client.request(
            "tools/call",
            Some(json!({
                "name": "egroup_query",
                "arguments": {
                    "operation": "tyAssetsRentDelngDtlsListApi",
                    "beginDate": "20250101"
                }
            })),
        );
        assert_eq!(typo_resp["result"]["isError"], true);
        assert_eq!(
            typo_resp["result"]["structuredContent"]["error_kind"],
            "invalid_input"
        );

        // Cross-mode parameter misuse on egroup_lookup_opendart rejected pre-flight
        let cross_mode_1 = client.request(
            "tools/call",
            Some(json!({
                "name": "egroup_lookup_opendart",
                "arguments": {
                    "mode": "corp_code",
                    "corp_code": "00126380"
                }
            })),
        );
        assert_eq!(cross_mode_1["result"]["isError"], true);
        assert_eq!(
            cross_mode_1["result"]["structuredContent"]["error_kind"],
            "invalid_input"
        );

        let cross_mode_2 = client.request(
            "tools/call",
            Some(json!({
                "name": "egroup_lookup_opendart",
                "arguments": {
                    "mode": "company",
                    "corp_code": "00126380",
                    "query": "합성"
                }
            })),
        );
        assert_eq!(cross_mode_2["result"]["isError"], true);
        assert_eq!(
            cross_mode_2["result"]["structuredContent"]["error_kind"],
            "invalid_input"
        );

        // Documented camelCase aliases (`ftcPath`, `dartPath`) + Unicode relative paths succeed
        let join_ok = client.request(
            "tools/call",
            Some(json!({
                "name": "egroup_join_dart",
                "arguments": {
                    "ftcPath": "한글 작업공간/공정위.json",
                    "dartPath": "한글 작업공간/다트.json"
                }
            })),
        );
        assert_ne!(join_ok["result"]["isError"], true, "join failed: {join_ok}");
        assert_eq!(
            join_ok["result"]["structuredContent"]["matched_exact_count"],
            1
        );

        let (status, _raw_out, stderr_text) = client.finish();
        assert!(status.success());
        assert!(!stderr_text.contains(secret_probe));
    }

    // 2. Legacy initialize fallback when client offers "2026-07-28" on legacy initialize method
    {
        let mut client = RawMcpClient::spawn(ws.path(), &[]);
        let init_fallback = client.request(
            "initialize",
            Some(json!({
                "protocolVersion": "2026-07-28",
                "capabilities": {},
                "clientInfo": { "name": "fallback-probe", "version": "1.0.0" }
            })),
        );
        assert_eq!(init_fallback["result"]["protocolVersion"], "2025-11-25");
        let (status, _, _) = client.finish();
        assert!(status.success());
    }

    // 3. Modern MCP 2026-07-28 handshake-less mode: `server/discover` + inline `_meta`
    {
        let mut client = RawMcpClient::spawn(ws.path(), &[]);
        let inline_meta = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}
        });

        // Pre-init request without `_meta` returns -32602 (missing required SEP-2575 _meta keys)
        let missing_meta = client.request("server/discover", Some(json!({})));
        assert_eq!(missing_meta["error"]["code"].as_i64(), Some(-32602));

        // Valid 2026-07-28 `server/discover` probe with inline `_meta`
        let discover = client.request(
            "server/discover",
            Some(json!({
                "_meta": inline_meta.clone()
            })),
        );
        let supported = discover["result"]["supportedVersions"]
            .as_array()
            .expect("supportedVersions array");
        assert!(supported.iter().any(|v| v == "2026-07-28"));
        assert!(supported.iter().any(|v| v == "2025-11-25"));
        assert_eq!(
            discover["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
            "korea-egroup-mcp"
        );
        assert!(discover["result"]["capabilities"]["tools"].is_object());

        let list = client.request(
            "tools/list",
            Some(json!({
                "_meta": inline_meta.clone()
            })),
        );
        assert_eq!(
            list["result"]["tools"].as_array().map(Vec::len),
            Some(5),
            "2026-07-28 handshake-less tools/list failed: {list}"
        );

        let call = client.request(
            "tools/call",
            Some(json!({
                "_meta": inline_meta,
                "name": "egroup_list_operations",
                "arguments": { "filter": "holdingProg" }
            })),
        );
        assert_ne!(call["result"]["isError"], true);
        assert_eq!(call["result"]["structuredContent"]["count"], 1);

        let (status, _, _) = client.finish();
        assert!(status.success());
    }

    // 4. Unsupported inline `_meta` protocol version returns JSON-RPC -32022 and recovers cleanly
    // when client retries with supported 2026-07-28 inline `_meta`.
    {
        let mut client = RawMcpClient::spawn(ws.path(), &[]);
        let bad_ver = client.request(
            "tools/list",
            Some(json!({
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "1999-01-01",
                    "io.modelcontextprotocol/clientCapabilities": {}
                }
            })),
        );
        assert_eq!(
            bad_ver["error"]["code"].as_i64(),
            Some(-32022),
            "expected -32022 UnsupportedProtocolVersionError, got {bad_ver}"
        );
        let recovered = client.request(
            "tools/list",
            Some(json!({
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities": {}
                }
            })),
        );
        assert_eq!(
            recovered["result"]["tools"].as_array().map(Vec::len),
            Some(5)
        );
        let (status, _, _) = client.finish();
        assert!(status.success());
    }
}

#[test]
fn audit_server_json_keyless_launch_metadata_and_offline_stdio_smoke() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("server.json");
    let raw_manifest = std::fs::read_to_string(&manifest_path).expect("read server.json");
    let manifest: Value = serde_json::from_str(&raw_manifest).expect("valid server.json");

    assert_eq!(manifest["name"], "io.github.kyu7002/korea-egroup-mcp");
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));

    let pkg = &manifest["packages"][0];
    assert_eq!(pkg["registryType"], "cargo");
    assert_eq!(pkg["identifier"], env!("CARGO_PKG_NAME"));
    assert_eq!(pkg["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(pkg["transport"]["type"], "stdio");
    assert_eq!(
        pkg["packageArguments"],
        json!([{ "type": "positional", "value": "mcp" }])
    );

    let env_vars = pkg["environmentVariables"]
        .as_array()
        .expect("environmentVariables array");
    assert_eq!(env_vars.len(), 2);

    let egroup = env_vars
        .iter()
        .find(|v| v["name"] == "EGROUP_API_KEY")
        .expect("EGROUP_API_KEY entry");
    assert_eq!(egroup["isRequired"], false);
    assert_eq!(egroup["isSecret"], true);
    let egroup_desc = egroup["description"].as_str().expect("description string");
    assert!(egroup_desc.contains("egroup_get_public_ym"));
    assert!(egroup_desc.contains("egroup_query"));
    assert!(egroup_desc.to_ascii_lowercase().contains("live"));

    let dart = env_vars
        .iter()
        .find(|v| v["name"] == "DART_API_KEY")
        .expect("DART_API_KEY entry");
    assert_eq!(dart["isRequired"], false);
    assert_eq!(dart["isSecret"], true);

    // Keyless launch and offline operation-list call using packaged stdio command (`mcp`)
    let ws = TempDir::new().expect("tempdir");
    let mut client = RawMcpClient::spawn(ws.path(), &[]);
    let init = client.request(
        "initialize",
        Some(json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "registry-keyless-smoke", "version": "0.1.0" }
        })),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "korea-egroup-mcp");
    client.notify("notifications/initialized", None);

    let tools = client.request("tools/list", Some(json!({})));
    assert_eq!(tools["result"]["tools"].as_array().map(Vec::len), Some(5));

    let ops = client.request(
        "tools/call",
        Some(json!({
            "name": "egroup_list_operations",
            "arguments": {}
        })),
    );
    assert_ne!(ops["result"]["isError"], true);
    assert_eq!(ops["result"]["structuredContent"]["count"], 16);

    let (status, _, _) = client.finish();
    assert!(status.success());
}

fn find_python311() -> Option<String> {
    for cand in ["python3", "python"] {
        if let Ok(out) = Command::new(cand)
            .args([
                "-c",
                "import sys, tomllib; assert sys.version_info >= (3, 11)",
            ])
            .output()
            && out.status.success()
        {
            return Some(cand.to_string());
        }
    }
    None
}

#[test]
fn audit_release_workflow_pins_tag_guard_and_deterministic_packaging() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. Verify Cargo.toml preserves MSRV 1.88
    let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        cargo_toml.contains("rust-version = \"1.88\""),
        "Cargo.toml MSRV 1.88 must remain unchanged"
    );

    // 2. Verify all external `uses:` in release/publication workflows are pinned to 40-hex commit SHAs
    for wf_rel in [
        ".github/workflows/release.yml",
        ".github/workflows/publish-cargo.yml",
        ".github/workflows/publish-registry.yml",
    ] {
        let wf_text =
            std::fs::read_to_string(manifest_dir.join(wf_rel)).expect("read workflow file");
        for line in wf_text.lines() {
            let trimmed = line.trim_start();
            let rest = trimmed
                .strip_prefix("- uses:")
                .or_else(|| trimmed.strip_prefix("uses:"));
            if let Some(raw_val) = rest {
                let target = raw_val
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'');
                if target.starts_with("./") {
                    continue;
                }
                let (_, rev) = target
                    .split_once('@')
                    .unwrap_or_else(|| panic!("missing @ref in {wf_rel}: {target}"));
                assert!(
                    rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()),
                    "external Action in {wf_rel} must be pinned to 40-hex SHA, got {target}"
                );
            }
        }
    }

    // 3. Verify release.yml preserves all 6 targets and guards GitHub Release publishing strictly to tag push
    let release_yml = std::fs::read_to_string(manifest_dir.join(".github/workflows/release.yml"))
        .expect("release.yml");
    for expected_target in [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-pc-windows-msvc",
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
    ] {
        assert!(
            release_yml.contains(expected_target),
            "release.yml missing target {expected_target}"
        );
    }
    assert!(
        release_yml.contains(
            "github.event_name == 'push' && github.ref_type == 'tag' && startsWith(github.ref, 'refs/tags/v')"
        ),
        "release.yml must guard publishing strictly to tag push events"
    );

    // 4. Execute packaging regression checks across both .zip and .tar.gz against the real binary
    let Some(py) = find_python311() else {
        panic!("Python >= 3.11 required to run deterministic packaging regression test");
    };
    let script = manifest_dir.join(".github/scripts/package_release.py");
    let bin_exe = Path::new(env!("CARGO_BIN_EXE_korea-egroup-mcp"));
    let host_target = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        "aarch64-apple-darwin"
    } else {
        "x86_64-unknown-linux-gnu"
    };

    let tmp_a = TempDir::new().expect("tmp_a");
    let tmp_b = TempDir::new().expect("tmp_b");
    let fixed_commit = "27e98ca2c90185c171f65ca4d4f652242ab2d400";
    let fixed_epoch = "1795972115";

    for (ext, other_target) in [
        ("zip", host_target),
        (
            "tar.gz",
            if cfg!(windows) {
                "x86_64-pc-windows-msvc"
            } else {
                host_target
            },
        ),
    ] {
        let dist_1 = tmp_a.path().join(format!("dist_{ext}"));
        let dist_2 = tmp_b.path().join(format!("dist_{ext}"));

        for dist in [&dist_1, &dist_2] {
            let out = Command::new(&py)
                .arg(&script)
                .args([
                    "package",
                    "--repo-root",
                    manifest_dir.to_str().unwrap(),
                    "--target",
                    other_target,
                    "--archive-ext",
                    ext,
                    "--ref-name",
                    &format!("v{}", env!("CARGO_PKG_VERSION")),
                    "--ref-type",
                    "tag",
                    "--bin-path",
                    bin_exe.to_str().unwrap(),
                    "--dist-dir",
                    dist.to_str().unwrap(),
                    "--source-commit",
                    fixed_commit,
                    "--source-date-epoch",
                    fixed_epoch,
                ])
                .output()
                .expect("run package_release.py");
            assert!(
                out.status.success(),
                "package_release.py ({ext}) failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let archive_name = format!(
            "korea-egroup-mcp-v{}-{other_target}.{ext}",
            env!("CARGO_PKG_VERSION")
        );
        let bytes_1 = std::fs::read(dist_1.join(&archive_name)).expect("archive 1");
        let bytes_2 = std::fs::read(dist_2.join(&archive_name)).expect("archive 2");
        assert_eq!(
            bytes_1, bytes_2,
            "independent archive builds for {ext} must be byte-for-byte identical"
        );

        // Consolidate check
        let con_out = Command::new(&py)
            .arg(&script)
            .args([
                "consolidate",
                "--artifacts-dir",
                dist_1.to_str().unwrap(),
                "--expect-count",
                "1",
            ])
            .output()
            .expect("consolidate");
        assert!(
            con_out.status.success(),
            "consolidate failed: {}",
            String::from_utf8_lossy(&con_out.stderr)
        );
        assert!(dist_1.join("SHA256SUMS.txt").is_file());
        assert!(dist_1.join("BUILD_INPUTS.json").is_file());
    }

    // 5. Negative check: mismatched tag ref must fail pre-flight
    let bad_tag_dist = tmp_a.path().join("bad_tag");
    let bad_tag = Command::new(&py)
        .arg(&script)
        .args([
            "package",
            "--repo-root",
            manifest_dir.to_str().unwrap(),
            "--target",
            host_target,
            "--archive-ext",
            "zip",
            "--ref-name",
            "v9.9.9",
            "--ref-type",
            "tag",
            "--bin-path",
            bin_exe.to_str().unwrap(),
            "--dist-dir",
            bad_tag_dist.to_str().unwrap(),
            "--source-commit",
            fixed_commit,
            "--source-date-epoch",
            fixed_epoch,
        ])
        .output()
        .expect("run bad tag check");
    assert!(
        !bad_tag.status.success(),
        "mismatched tag ref must be rejected"
    );

    // 6. Negative check: broken relative link in README.md must fail post-extraction link validation
    let broken_repo = tmp_b.path().join("broken_repo");
    std::fs::create_dir_all(broken_repo.join("docs")).expect("broken_repo docs");
    std::fs::copy(
        manifest_dir.join("Cargo.toml"),
        broken_repo.join("Cargo.toml"),
    )
    .unwrap();
    for rel in [
        "CHANGELOG.md",
        "CONTRIBUTING.md",
        "LICENSE",
        "README.en.md",
        "README.md",
        "SECURITY.md",
        "THIRD_PARTY_NOTICES.md",
        "deny.toml",
        "docs/COMPATIBILITY.md",
        "docs/ENCODING.md",
        "docs/INSTALL.en.md",
        "docs/INSTALL.md",
        "docs/OFFICIAL_API_TERMS.md",
        "docs/WRITING_GUIDE.md",
    ] {
        std::fs::copy(manifest_dir.join(rel), broken_repo.join(rel)).unwrap();
    }
    let mut readme = std::fs::read_to_string(broken_repo.join("README.md")).unwrap();
    readme.push_str("\n[깨진 링크](docs/DOES_NOT_EXIST.md)\n");
    std::fs::write(broken_repo.join("README.md"), readme).unwrap();

    let broken_dist = tmp_b.path().join("broken_dist");
    let broken_out = Command::new(&py)
        .arg(&script)
        .args([
            "package",
            "--repo-root",
            broken_repo.to_str().unwrap(),
            "--target",
            host_target,
            "--archive-ext",
            "zip",
            "--ref-name",
            "main",
            "--ref-type",
            "branch",
            "--bin-path",
            bin_exe.to_str().unwrap(),
            "--dist-dir",
            broken_dist.to_str().unwrap(),
            "--source-commit",
            fixed_commit,
            "--source-date-epoch",
            fixed_epoch,
        ])
        .output()
        .expect("run broken link check");
    assert!(
        !broken_out.status.success(),
        "broken archive-relative link must fail validation"
    );
}
