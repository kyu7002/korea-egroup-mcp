#![forbid(unsafe_code)]

use korea_egroup_mcp::{
    ClientConfig, EgroupError, EgroupHttpClient, FetchBudget, FetchOptions, JoinStatus,
    OPENDART_API_BASE_URL, OpenDartClient, OperationId, QueryParams, TlsBackendKind,
    XmlParseLimits, ZipLimits, build_endpoint_url, fetch_all_pages, fetch_public_ym,
    join_ftc_with_dart, load_ftc_api_key, load_opendart_api_key, normalize_jurir_no,
    redact_secrets,
};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use url::Url;

fn live_fetch_options() -> FetchOptions {
    FetchOptions {
        budget: FetchBudget {
            max_pages: 2,
            max_requests: 2,
            max_bytes: 4 * 1024 * 1024,
            rate_limit_per_sec: NonZeroU32::new(2),
        },
        fetch_all_pages: false,
        xml_limits: XmlParseLimits::default(),
    }
}

#[tokio::test]
#[ignore = "opt-in live API smoke test; requires EGROUP_API_KEY or DATA_GO_KR_API_KEY"]
async fn live_ftc_public_ym_and_designated_group_smoke() {
    let api_key = match load_ftc_api_key() {
        Ok(key) => key,
        Err(EgroupError::MissingApiKey { .. }) => {
            eprintln!(
                "[live_smoke] SKIPPED (not executed): set EGROUP_API_KEY or DATA_GO_KR_API_KEY to run FTC live smoke"
            );
            return;
        }
        Err(err) => panic!(
            "failed to load FTC API key: {}",
            redact_secrets(&err.to_string(), &[])
        ),
    };

    let client =
        EgroupHttpClient::ftc_from_env_or_default(ClientConfig::default()).unwrap_or_else(|err| {
            panic!(
                "client init failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            )
        });

    let options = live_fetch_options();
    let (ym_res, ym_entries) =
        fetch_public_ym(&client, &api_key, Some("0001"), None, &options, None)
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "publicYmListApi live call failed: {}",
                    redact_secrets(&err.to_string(), &[&api_key])
                )
            });

    assert!(
        !ym_entries.is_empty(),
        "publicYmListApi (jobSeCode=0001) returned zero disclosure periods"
    );
    let latest_ym = ym_entries
        .iter()
        .map(|entry| entry.othbc_ym.as_str())
        .max()
        .expect("non-empty entries")
        .to_string();
    assert_eq!(latest_ym.len(), 6);
    assert!(latest_ym.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(ym_res.pages_fetched, 1);

    let spec = OperationId::AppnGroupSttusList.spec();
    let query = QueryParams {
        presentn_year: Some(latest_ym),
        page_no: 1,
        num_of_rows: 5,
        ..QueryParams::default()
    };
    let group_res = fetch_all_pages(&client, spec, &query, &api_key, &options, None)
        .await
        .unwrap_or_else(|err| {
            panic!(
                "appnGroupSttusListApi live call failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            )
        });

    assert_eq!(group_res.pages_fetched, 1);
    assert!(group_res.items.len() <= 5);
    assert_eq!(group_res.provenance.raw_sha256s.len(), 1);
    eprintln!(
        "[live_smoke] PASS: publicYmListApi & appnGroupSttusListApi (pages={}, rows={})",
        group_res.pages_fetched,
        group_res.items.len()
    );
}

#[tokio::test]
#[ignore = "opt-in live API smoke test; requires EGROUP_API_KEY or DATA_GO_KR_API_KEY"]
async fn live_ftc_url_exceptions_and_cutoff_smoke() {
    let api_key = match load_ftc_api_key() {
        Ok(key) => key,
        Err(EgroupError::MissingApiKey { .. }) => {
            eprintln!(
                "[live_smoke] SKIPPED (not executed): set EGROUP_API_KEY or DATA_GO_KR_API_KEY to run FTC URL exception live smoke"
            );
            return;
        }
        Err(err) => panic!(
            "failed to load FTC API key: {}",
            redact_secrets(&err.to_string(), &[])
        ),
    };

    let client =
        EgroupHttpClient::ftc_from_env_or_default(ClientConfig::default()).unwrap_or_else(|err| {
            panic!(
                "client init failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            )
        });
    let options = live_fetch_options();

    // Resolve latest holding-company disclosure YM (0003) or fallback to a valid YYYYMM.
    let holding_ym =
        match fetch_public_ym(&client, &api_key, Some("0003"), None, &options, None).await {
            Ok((_, entries)) => entries
                .iter()
                .map(|e| e.othbc_ym.as_str())
                .max()
                .map(ToString::to_string)
                .unwrap_or_else(|| "202406".to_string()),
            Err(err) => panic!(
                "publicYmListApi (0003) live call failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            ),
        };

    // URL Exception #1: 15091909 uses single-t `holdingProgCompStusListApi`.
    let holding_query = QueryParams {
        presentn_ym: Some(holding_ym),
        page_no: 1,
        num_of_rows: 3,
        ..QueryParams::default()
    };
    let holding_res = fetch_all_pages(
        &client,
        OperationId::HoldingProgCompStusList.spec(),
        &holding_query,
        &api_key,
        &options,
        None,
    )
    .await
    .unwrap_or_else(|err| {
        panic!(
            "holdingProgCompStusListApi live call failed: {}",
            redact_secrets(&err.to_string(), &[&api_key])
        )
    });
    assert!(holding_res.items.len() <= 3);

    // Resolve latest enterprise-group disclosure YM (0001) or fallback to a valid YYYYMM.
    let group_ym =
        match fetch_public_ym(&client, &api_key, Some("0001"), None, &options, None).await {
            Ok((_, entries)) => entries
                .iter()
                .map(|e| e.othbc_ym.as_str())
                .max()
                .map(ToString::to_string)
                .unwrap_or_else(|| "202405".to_string()),
            Err(err) => panic!(
                "publicYmListApi (0001) live call failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            ),
        };

    // URL Exception #2b: 15093666 `innerQotaEqltrmCmprAssetsListApi`.
    let assets_query = QueryParams {
        presentn_ym: Some(group_ym),
        page_no: 1,
        num_of_rows: 3,
        ..QueryParams::default()
    };
    let assets_res = fetch_all_pages(
        &client,
        OperationId::InnerQotaEqltrmCmprAssetsList.spec(),
        &assets_query,
        &api_key,
        &options,
        None,
    )
    .await
    .unwrap_or_else(|err| {
        panic!(
            "innerQotaEqltrmCmprAssetsListApi live call failed: {}",
            redact_secrets(&err.to_string(), &[&api_key])
        )
    });
    assert!(assets_res.items.len() <= 3);

    // Post-202305 cutoff check: 15091902 (`typeOfBusinessCompSttusListApi`).
    let cutoff_query = QueryParams {
        presentn_year: Some("202405".to_string()),
        page_no: 1,
        num_of_rows: 3,
        ..QueryParams::default()
    };
    let cutoff_res = fetch_all_pages(
        &client,
        OperationId::TypeOfBusinessCompSttusList.spec(),
        &cutoff_query,
        &api_key,
        &options,
        None,
    )
    .await
    .unwrap_or_else(|err| {
        panic!(
            "typeOfBusinessCompSttusListApi live call failed: {}",
            redact_secrets(&err.to_string(), &[&api_key])
        )
    });
    assert!(
        cutoff_res.warnings.iter().any(|w| w.contains("202305")),
        "expected 202305 cutoff warning for typeOfBusinessCompSttusListApi"
    );

    eprintln!(
        "[live_smoke] PASS: holdingProgCompStusListApi (rows={}), innerQotaEqltrmCmprAssetsListApi (rows={}), typeOfBusinessCompSttusListApi post-202305 (rows={})",
        holding_res.items.len(),
        assets_res.items.len(),
        cutoff_res.items.len()
    );
}

#[tokio::test]
#[ignore = "opt-in live API smoke test; requires DART_API_KEY or OPENDART_API_KEY"]
async fn live_opendart_company_corpcode_and_in_memory_join_smoke() {
    let api_key = match load_opendart_api_key() {
        Ok(Some(key)) => key,
        Ok(None) => {
            eprintln!(
                "[live_smoke] SKIPPED (not executed): set DART_API_KEY or OPENDART_API_KEY to run OpenDART live smoke"
            );
            return;
        }
        Err(err) => panic!(
            "failed to load OpenDART API key: {}",
            redact_secrets(&err.to_string(), &[])
        ),
    };

    let client = OpenDartClient::from_env_with_config(ClientConfig {
        max_response_bytes: 20 * 1024 * 1024,
        ..ClientConfig::default()
    })
    .unwrap_or_else(|err| {
        panic!(
            "OpenDART client init failed: {}",
            redact_secrets(&err.to_string(), &[&api_key])
        )
    });

    let zip_limits = ZipLimits {
        max_compressed_bytes: 20 * 1024 * 1024,
        max_uncompressed_bytes: 64 * 1024 * 1024,
        max_entries: 10,
        max_compression_ratio: 100,
    };
    let corp_entries = client
        .fetch_corp_code_zip(zip_limits)
        .await
        .unwrap_or_else(|err| {
            panic!(
                "OpenDART corpCode.xml live call failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            )
        });
    assert!(
        !corp_entries.is_empty(),
        "corpCode.xml returned zero entries"
    );
    assert_eq!(corp_entries[0].corp_code.len(), 8);

    // Select a listed entry if available, or fall back to an 8-digit code from the master list.
    let target_code = corp_entries
        .iter()
        .find(|entry| {
            entry
                .stock_code
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        })
        .unwrap_or(&corp_entries[0])
        .corp_code
        .clone();

    let company = client
        .fetch_company(&target_code)
        .await
        .unwrap_or_else(|err| {
            panic!(
                "OpenDART company.json live call failed: {}",
                redact_secrets(&err.to_string(), &[&api_key])
            )
        });
    assert_eq!(company.corp_code.len(), 8);

    if let Some(raw_jurir) = company.jurir_no.as_deref()
        && !raw_jurir.trim().is_empty()
    {
        if let Ok(normalized) = normalize_jurir_no(raw_jurir) {
            let mut synthetic_ftc_row = BTreeMap::new();
            synthetic_ftc_row.insert("jurirno".to_string(), normalized);
            synthetic_ftc_row.insert("entrprsNm".to_string(), company.corp_name.clone());
            let report = join_ftc_with_dart(&[synthetic_ftc_row], std::slice::from_ref(&company));
            assert_eq!(report.total_ftc_records, 1);
            assert_eq!(report.rows[0].status, JoinStatus::MatchedExact);
        } else {
            eprintln!(
                "[live_smoke] NOTE: selected company has non-13-digit jurir_no; skipping in-memory join check"
            );
        }
    }

    eprintln!(
        "[live_smoke] PASS: OpenDART corpCode.xml (entries={}) & company.json verified in memory",
        corp_entries.len()
    );
}

#[tokio::test]
#[ignore = "opt-in keyless live TLS transport handshake check against official endpoints"]
async fn live_keyless_tls_transport_handshake_smoke() {
    let ftc = EgroupHttpClient::new_ftc(ClientConfig::default()).unwrap();
    assert_eq!(ftc.tls_backend(), TlsBackendKind::Rustls);
    let ftc_url = build_endpoint_url(ftc.base_url(), OperationId::PublicYmList.spec()).unwrap();
    let ftc_res = ftc
        .get_with_secret(&ftc_url, &[("pageNo", "1".to_string())], None)
        .await
        .unwrap_or_else(|err| panic!("FTC keyless TLS/HTTP probe failed: {err}"));
    assert!(
        matches!(ftc_res.status, 200 | 400 | 401 | 403),
        "unexpected FTC keyless HTTP status: {}",
        ftc_res.status
    );

    let opendart = EgroupHttpClient::new_opendart(ClientConfig::default()).unwrap();
    assert_eq!(opendart.tls_backend(), TlsBackendKind::NativeTls);
    let dart_url = Url::parse(&format!("{OPENDART_API_BASE_URL}/company.json")).unwrap();
    match opendart
        .get_with_secret(&dart_url, &[("corp_code", "00126380".to_string())], None)
        .await
    {
        Ok(resp) => {
            assert!(
                (200..500).contains(&resp.status),
                "unexpected OpenDART keyless HTTP status: {}",
                resp.status
            );
            eprintln!(
                "[live_smoke] PASS: keyless TLS handshakes succeeded (FTC status={}, OpenDART status={})",
                ftc_res.status, resp.status
            );
        }
        Err(EgroupError::RedirectBlocked) => {
            // Keyless OpenDART requests may return HTTP 302 after completing TLS 1.2;
            // RedirectBlocked proves the TLS handshake and HTTP response read succeeded.
            eprintln!(
                "[live_smoke] PASS: keyless TLS handshakes succeeded (FTC status={}, OpenDART HTTP redirect blocked post-TLS)",
                ftc_res.status
            );
        }
        Err(err) => panic!("OpenDART keyless TLS handshake failed: {err}"),
    }
}
