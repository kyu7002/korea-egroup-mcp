use crate::budget::{BudgetTracker, FetchBudget};
use crate::cache::CacheStore;
use crate::client::EgroupHttpClient;
use crate::error::{EgroupError, Result};
use crate::provenance::{
    PageProvenance, Provenance, sanitize_query_params, sha256_hex, utc_now_rfc3339,
};
use crate::registry::{OperationId, OperationSpec, QueryParams, build_query_params};
use crate::security::{SecretString, redact_secrets};
use crate::xml::{XmlParseLimits, parse_ftc_response_with_secrets};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub budget: FetchBudget,
    pub fetch_all_pages: bool,
    pub xml_limits: XmlParseLimits,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            budget: FetchBudget::default(),
            fetch_all_pages: true,
            xml_limits: XmlParseLimits::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaginatedResult {
    pub operation: OperationId,
    pub items: Vec<BTreeMap<String, String>>,
    pub pages_fetched: usize,
    pub reported_total_count: Option<u64>,
    pub warnings: Vec<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicYmEntry {
    pub job_se_code: String,
    pub othbc_ym: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreshnessCheck {
    pub requested_ym: String,
    pub available_yms: Vec<String>,
    pub latest_available_ym: Option<String>,
    pub is_available: bool,
    pub warning: Option<String>,
}

pub async fn fetch_all_pages(
    client: &EgroupHttpClient,
    spec: &OperationSpec,
    query: &QueryParams,
    api_key: &SecretString,
    options: &FetchOptions,
    cache: Option<&CacheStore>,
) -> Result<PaginatedResult> {
    let initial_params = build_query_params(spec, query)?;
    let initial_sanitized = sanitize_query_params(&initial_params, &[api_key]);

    let mut warnings = Vec::new();
    if let Some(cutoff) = spec.availability_cutoff
        && let Some(req_ym) = query
            .presentn_year
            .as_deref()
            .or(query.presentn_ym.as_deref())
            .map(str::trim)
        && req_ym > cutoff
    {
        warnings.push(format!(
            "{} ({}) provides data only up to {cutoff}; requested period '{req_ym}' is after the cutoff and may return empty results",
            spec.operation_path, spec.data_id,
        ));
    }

    let mut tracker = BudgetTracker::new(options.budget.clone());
    let mut current_page = query.page_no;
    let mut expected_total_count: Option<Option<u64>> = None;
    let mut all_items: Vec<BTreeMap<String, String>> = Vec::new();
    let mut prior_page_items: HashSet<BTreeMap<String, String>> = HashSet::new();
    let mut page_traces: Vec<PageProvenance> = Vec::new();

    loop {
        tracker.ensure_page_capacity()?;

        let page_query = QueryParams {
            page_no: current_page,
            ..query.clone()
        };
        let params = build_query_params(spec, &page_query)?;
        let sanitized_params = sanitize_query_params(&params, &[api_key]);
        let cache_key = CacheStore::build_cache_key(spec, &sanitized_params, current_page);

        let cached_hit = match cache {
            Some(store) => store.get(spec, &cache_key).await?,
            None => None,
        };

        let (page, trace) = if let Some(cached) = cached_hit {
            tracker.record_cache_hit_page()?;
            let trace = PageProvenance {
                page_no: current_page,
                http_status: cached.http_status,
                redacted_url: cached.redacted_url,
                sha256: cached.sha256,
                byte_len: cached.byte_len,
                from_cache: true,
                fetched_at_utc: cached.fetched_at_utc,
            };
            (cached.page, trace)
        } else {
            tracker.acquire_network_request().await?;
            let payload = client.fetch_operation(spec, &params, api_key).await?;
            tracker.record_network_response(payload.body.len())?;

            let page =
                parse_ftc_response_with_secrets(&payload, spec, &options.xml_limits, &[api_key])?;
            let redacted_url =
                redact_secrets(&client.redacted_operation_url(spec, &params)?, &[api_key]);
            let sha256 = sha256_hex(&payload.body);
            let fetched_at_utc = utc_now_rfc3339();

            if let Some(store) = cache {
                store
                    .put_success(
                        spec,
                        &cache_key,
                        &sanitized_params,
                        &page,
                        &payload.body,
                        payload.status,
                        &redacted_url,
                        &fetched_at_utc,
                        &[api_key],
                    )
                    .await?;
            }

            let trace = PageProvenance {
                page_no: current_page,
                http_status: payload.status,
                redacted_url,
                sha256,
                byte_len: payload.body.len(),
                from_cache: false,
                fetched_at_utc,
            };
            (page, trace)
        };

        if let Some(resp_page_no) = page.header.page_no
            && resp_page_no != current_page
        {
            return Err(EgroupError::PaginationAnomaly {
                reason: format!(
                    "response pageNo ({resp_page_no}) does not match requested pageNo ({current_page})"
                ),
            });
        }

        match expected_total_count {
            None => {
                expected_total_count = Some(page.header.total_count);
            }
            Some(Some(prev_total)) => match page.header.total_count {
                Some(curr_total) if curr_total != prev_total => {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: format!(
                            "totalCount mismatch across pages: page {} reported {prev_total}, page {current_page} reported {curr_total}",
                            query.page_no
                        ),
                    });
                }
                None => {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: format!(
                            "page {current_page} omitted totalCount after earlier page reported {prev_total}"
                        ),
                    });
                }
                Some(_) => {}
            },
            Some(None) => {
                if let Some(curr_total) = page.header.total_count {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: format!(
                            "page {current_page} introduced totalCount ({curr_total}) after earlier page omitted it"
                        ),
                    });
                }
            }
        }

        // Cross-page duplicate detection (only against prior pages, never intra-page)
        if !page_traces.is_empty() && !page.items.is_empty() {
            for item in &page.items {
                if prior_page_items.contains(item) {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: format!(
                            "duplicate item detected on page {current_page} that was already returned on an earlier page"
                        ),
                    });
                }
            }
        }

        all_items.extend(page.items.iter().cloned());
        for item in &page.items {
            prior_page_items.insert(item.clone());
        }
        page_traces.push(trace);

        let effective_total = expected_total_count.flatten();
        match effective_total {
            Some(0) => {
                if !all_items.is_empty() {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: "received non-empty items when totalCount is 0".to_string(),
                    });
                }
                break;
            }
            Some(tc) => {
                let prior_offset = u64::from(query.page_no.saturating_sub(1))
                    .saturating_mul(u64::from(query.num_of_rows));
                let collected = all_items.len() as u64;
                let effective_collected = prior_offset.saturating_add(collected);

                if collected > tc || (!page.items.is_empty() && effective_collected > tc) {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: format!(
                            "collected item count ({effective_collected}) exceeds reported totalCount ({tc})"
                        ),
                    });
                }
                if effective_collected >= tc {
                    break;
                }
                if !options.fetch_all_pages {
                    if page.items.is_empty() {
                        return Err(EgroupError::PaginationAnomaly {
                            reason: format!(
                                "truncated pagination: page {current_page} returned 0 items ({effective_collected}/{tc} collected)"
                            ),
                        });
                    }
                    break;
                }
                if page.items.is_empty() {
                    return Err(EgroupError::PaginationAnomaly {
                        reason: format!(
                            "truncated pagination: page {current_page} returned 0 items ({effective_collected}/{tc} collected)"
                        ),
                    });
                }
            }
            None => {
                if !options.fetch_all_pages
                    || page.items.is_empty()
                    || page.items.len() < query.num_of_rows as usize
                {
                    break;
                }
            }
        }

        current_page =
            current_page
                .checked_add(1)
                .ok_or_else(|| EgroupError::PaginationAnomaly {
                    reason: "pageNo integer overflow".to_string(),
                })?;
    }

    let reported_total_count = expected_total_count.flatten();
    let pages_fetched = page_traces.len();
    let provenance = Provenance::build(
        spec,
        query,
        initial_sanitized,
        reported_total_count,
        page_traces,
        warnings.clone(),
        &[api_key],
    );

    Ok(PaginatedResult {
        operation: spec.id,
        items: all_items,
        pages_fetched,
        reported_total_count,
        warnings: provenance.warnings.clone(),
        provenance,
    })
}

pub fn extract_public_ym_entries(items: &[BTreeMap<String, String>]) -> Vec<PublicYmEntry> {
    items
        .iter()
        .filter_map(|item| {
            let job_se_code = item.get("jobSeCode")?.trim();
            let othbc_ym = item.get("othbcYm")?.trim();
            if job_se_code.is_empty() || othbc_ym.is_empty() {
                None
            } else {
                Some(PublicYmEntry {
                    job_se_code: job_se_code.to_string(),
                    othbc_ym: othbc_ym.to_string(),
                })
            }
        })
        .collect()
}

pub async fn fetch_public_ym(
    client: &EgroupHttpClient,
    api_key: &SecretString,
    job_se_code: Option<&str>,
    presentn_year: Option<&str>,
    options: &FetchOptions,
    cache: Option<&CacheStore>,
) -> Result<(PaginatedResult, Vec<PublicYmEntry>)> {
    let spec = OperationId::PublicYmList.spec();
    let query = QueryParams {
        job_se_code: job_se_code.map(ToString::to_string),
        presentn_year: presentn_year.map(ToString::to_string),
        ..QueryParams::default()
    };
    let result = fetch_all_pages(client, spec, &query, api_key, options, cache).await?;
    let entries = extract_public_ym_entries(&result.items);
    Ok((result, entries))
}

pub fn check_ym_freshness(
    spec: &OperationSpec,
    requested_ym: &str,
    available_entries: &[PublicYmEntry],
) -> FreshnessCheck {
    let target_job_code = match spec.id {
        OperationId::PublicYmList => None,
        OperationId::HoldingGenFinCompSttusList | OperationId::HoldingProgCompStusList => {
            Some("0003")
        }
        _ => Some("0001"),
    };

    let mut ym_set = BTreeSet::new();
    for entry in available_entries {
        if let Some(code) = target_job_code
            && entry.job_se_code != code
        {
            continue;
        }
        ym_set.insert(entry.othbc_ym.clone());
    }

    let available_yms: Vec<String> = ym_set.into_iter().collect();
    let latest_available_ym = available_yms.last().cloned();
    let trimmed_req = requested_ym.trim().to_string();
    let is_available = available_yms.iter().any(|ym| ym == &trimmed_req);

    let warning = if let Some(cutoff) = spec.availability_cutoff
        && trimmed_req.as_str() > cutoff
    {
        Some(format!(
            "{} ({}) provides data only up to {cutoff}; requested period '{trimmed_req}' is after the cutoff",
            spec.operation_path, spec.data_id
        ))
    } else if !is_available {
        let latest_desc = latest_available_ym.as_deref().unwrap_or("none");
        Some(format!(
            "requested period '{trimmed_req}' is not listed in publicYmListApi for {} (latest available: {latest_desc})",
            spec.operation_path
        ))
    } else {
        None
    };

    FreshnessCheck {
        requested_ym: trimmed_req,
        available_yms,
        latest_available_ym,
        is_available,
        warning,
    }
}
