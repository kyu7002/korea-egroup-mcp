#![forbid(unsafe_code)]

use clap::Parser;
use korea_egroup_mcp::cli::{Cli, CliOutcome, run};
use korea_egroup_mcp::security::{
    SecretString, load_ftc_api_key, load_opendart_api_key, redact_secrets,
};
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .try_init();

    let cli = match Cli::try_parse() {
        Ok(parsed) => parsed,
        Err(err) => {
            if matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                let _ = err.print();
                return ExitCode::SUCCESS;
            }
            let secrets = collect_runtime_and_arg_secrets();
            let secret_refs: Vec<&SecretString> = secrets.iter().collect();
            let pre_redacted = redact_secrets(&err.to_string(), &secret_refs);
            let scrubbed = scrub_key_flag_values(&pre_redacted);
            let redacted = redact_secrets(&scrubbed, &secret_refs);
            eprint!("{redacted}");
            if !redacted.ends_with('\n') {
                eprintln!();
            }
            return ExitCode::from(2);
        }
    };

    match run(cli).await {
        Ok(CliOutcome::Success) => ExitCode::SUCCESS,
        Err(err) => {
            let secrets = collect_runtime_and_arg_secrets();
            let secret_refs: Vec<&SecretString> = secrets.iter().collect();
            let redacted = redact_secrets(&err.to_string(), &secret_refs);
            eprintln!("error: {redacted}");
            ExitCode::from(1)
        }
    }
}

fn collect_runtime_and_arg_secrets() -> Vec<SecretString> {
    let mut secrets = Vec::new();
    if let Ok(key) = load_ftc_api_key() {
        secrets.push(key);
    }
    if let Ok(Some(key)) = load_opendart_api_key() {
        secrets.push(key);
    }

    const KEY_FLAGS: &[&str] = &[
        "--api-key",
        "--api_key",
        "--apikey",
        "--service-key",
        "--service_key",
        "--servicekey",
        "--dart-key",
        "--dart_key",
        "--dartkey",
        "--crtfc-key",
        "--crtfc_key",
        "--crtfckey",
    ];
    let mut expect_value = false;
    for arg in std::env::args().skip(1) {
        if expect_value {
            if let Ok(secret) = SecretString::new(arg) {
                secrets.push(secret);
            }
            expect_value = false;
            continue;
        }
        if KEY_FLAGS.iter().any(|flag| arg.eq_ignore_ascii_case(flag)) {
            expect_value = true;
            continue;
        }
        if let Some((flag_part, val_part)) = arg.split_once('=')
            && KEY_FLAGS
                .iter()
                .any(|flag| flag_part.eq_ignore_ascii_case(flag))
            && let Ok(secret) = SecretString::new(val_part)
        {
            secrets.push(secret);
        }
    }

    secrets
}

fn scrub_key_flag_values(input: &str) -> String {
    const PREFIXES: &[&str] = &[
        "--api-key=",
        "--api_key=",
        "--apikey=",
        "--service-key=",
        "--service_key=",
        "--servicekey=",
        "--dart-key=",
        "--dart_key=",
        "--dartkey=",
        "--crtfc-key=",
        "--crtfc_key=",
        "--crtfckey=",
    ];
    let mut out = input.to_string();
    for prefix in PREFIXES {
        let mut cursor = 0usize;
        while let Some(rel) = find_ascii_case_insensitive(&out[cursor..], prefix) {
            let start = cursor + rel;
            let val_start = start + prefix.len();
            if out[val_start..].starts_with("[REDACTED]") {
                cursor = val_start + "[REDACTED]".len();
                continue;
            }
            let val_end = out[val_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | ',' | ')' | ']'))
                .map_or(out.len(), |idx| val_start + idx);
            out.replace_range(val_start..val_end, "[REDACTED]");
            cursor = val_start + "[REDACTED]".len();
        }
    }
    out
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle.as_bytes();
    if n_bytes.is_empty() || h_bytes.len() < n_bytes.len() {
        return None;
    }
    (0..=h_bytes.len() - n_bytes.len()).find(|&idx| {
        haystack.is_char_boundary(idx)
            && haystack.is_char_boundary(idx + n_bytes.len())
            && h_bytes[idx..idx + n_bytes.len()].eq_ignore_ascii_case(n_bytes)
    })
}
