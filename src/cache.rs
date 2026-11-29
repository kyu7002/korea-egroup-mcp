use crate::error::{EgroupError, Result};
use crate::provenance::sha256_hex;
use crate::registry::{OperationId, OperationSpec};
use crate::security::{SecretString, redact_json_value, redact_secrets, validate_safe_path};
use crate::xml::ApiPage;
use moka::future::Cache;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const CACHE_DIR_ENV_VAR: &str = "EGROUP_CACHE_DIR";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheConfig {
    pub max_memory_entries: u64,
    pub memory_ttl: Duration,
    /// Opt-in disk cache directory. `None` disables all filesystem writes (default).
    pub disk_cache_dir: Option<PathBuf>,
    /// Workspace boundary root used with `validate_safe_path`.
    pub workspace_root: Option<PathBuf>,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            max_memory_entries: 256,
            memory_ttl: Duration::from_secs(300),
            disk_cache_dir: None,
            workspace_root: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub operation: OperationId,
    pub normalized_params: BTreeMap<String, String>,
    pub page_no: u32,
}

impl CacheKey {
    pub fn from_sanitized_params(
        operation: OperationId,
        sanitized_params: &BTreeMap<String, String>,
        page_no: u32,
    ) -> Self {
        let mut normalized = BTreeMap::new();
        for (k, v) in sanitized_params {
            if k.eq_ignore_ascii_case("serviceKey")
                || k.eq_ignore_ascii_case("crtfc_key")
                || k == "pageNo"
            {
                continue;
            }
            normalized.insert(k.clone(), v.clone());
        }
        Self {
            operation,
            normalized_params: normalized,
            page_no,
        }
    }

    pub fn key_hash(&self) -> String {
        let mut canonical = format!("op={}&pageNo={}", self.operation.as_str(), self.page_no);
        for (k, v) in &self.normalized_params {
            canonical.push('&');
            canonical.push_str(k);
            canonical.push('=');
            canonical.push_str(v);
        }
        sha256_hex(canonical.as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedPage {
    pub page: ApiPage,
    pub http_status: u16,
    pub sha256: String,
    pub byte_len: usize,
    pub redacted_url: String,
    pub fetched_at_utc: String,
    pub raw_rel_path: Option<String>,
    pub derived_rel_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub sha256: String,
    pub fetched_at_utc: String,
    pub operation: OperationId,
    pub data_id: String,
    pub page_no: u32,
    pub num_of_rows: u32,
    pub http_status: u16,
    pub total_count: Option<u64>,
    pub byte_len: usize,
    pub raw_rel_path: String,
    pub derived_rel_path: String,
    pub redacted_url: String,
    pub query_params: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct CacheStore {
    memory: Cache<CacheKey, CachedPage>,
    disk_root: Option<PathBuf>,
}

pub fn resolve_cache_dir(
    cli_cache_dir: Option<&Path>,
    workspace_root: &Path,
) -> Result<Option<PathBuf>> {
    resolve_cache_dir_with(cli_cache_dir, workspace_root, |name| {
        std::env::var(name).ok()
    })
}

pub fn resolve_cache_dir_with<F>(
    cli_cache_dir: Option<&Path>,
    workspace_root: &Path,
    mut lookup: F,
) -> Result<Option<PathBuf>>
where
    F: FnMut(&str) -> Option<String>,
{
    if let Some(dir) = cli_cache_dir {
        if dir.as_os_str().is_empty() {
            return Err(EgroupError::PathViolation {
                path: String::new(),
            });
        }
        if dir.to_string_lossy().trim().is_empty() {
            return Err(EgroupError::InvalidInput {
                field: "cache_dir".to_string(),
                reason: "cache_dir must not be blank or whitespace-only".to_string(),
            });
        }
        return validate_safe_path(workspace_root, dir).map(Some);
    }

    if let Some(env_val) = lookup(CACHE_DIR_ENV_VAR) {
        if env_val.bytes().any(|b| b == 0 || b == b'\r' || b == b'\n') {
            return Err(EgroupError::PathViolation {
                path: env_val.escape_default().to_string(),
            });
        }
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            return validate_safe_path(workspace_root, Path::new(trimmed)).map(Some);
        }
    }

    Ok(None)
}

impl CacheStore {
    pub fn new(config: CacheConfig) -> Result<Self> {
        let memory = Cache::builder()
            .max_capacity(config.max_memory_entries)
            .time_to_live(config.memory_ttl)
            .build();

        let disk_root = match config.disk_cache_dir {
            Some(candidate) => {
                if !candidate.as_os_str().is_empty()
                    && candidate.to_string_lossy().trim().is_empty()
                {
                    return Err(EgroupError::InvalidInput {
                        field: "cache_dir".to_string(),
                        reason: "cache_dir must not be blank or whitespace-only".to_string(),
                    });
                }
                let root = match config.workspace_root {
                    Some(ws) => ws,
                    None => std::env::current_dir().map_err(|_| EgroupError::PathViolation {
                        path: candidate.to_string_lossy().escape_default().to_string(),
                    })?,
                };
                let resolved = validate_safe_path(&root, &candidate)?;
                if resolved.exists() && !resolved.is_dir() {
                    return Err(EgroupError::InvalidInput {
                        field: "cache_dir".to_string(),
                        reason: format!(
                            "cache path '{}' exists and is not a directory",
                            resolved.display()
                        ),
                    });
                }
                Some(resolved)
            }
            None => None,
        };

        Ok(Self { memory, disk_root })
    }

    pub fn memory_only() -> Self {
        Self::new(CacheConfig::default()).expect("default memory-only CacheConfig is always valid")
    }

    pub fn disk_root(&self) -> Option<&Path> {
        self.disk_root.as_deref()
    }

    pub fn build_cache_key(
        spec: &OperationSpec,
        sanitized_params: &BTreeMap<String, String>,
        page_no: u32,
    ) -> CacheKey {
        CacheKey::from_sanitized_params(spec.id, sanitized_params, page_no)
    }

    pub async fn get(&self, spec: &OperationSpec, key: &CacheKey) -> Result<Option<CachedPage>> {
        if let Some(hit) = self.memory.get(key).await {
            return Ok(Some(hit));
        }

        let Some(disk_root) = &self.disk_root else {
            return Ok(None);
        };

        if !disk_root.exists() {
            return Ok(None);
        }

        let derived_rel = format!("derived/{}/{}.json", spec.operation_path, key.key_hash());
        let derived_path = validate_safe_path(disk_root, Path::new(&derived_rel))?;
        if !derived_path.exists() {
            return Ok(None);
        }

        let derived_bytes =
            std::fs::read(&derived_path).map_err(|err| EgroupError::InvalidInput {
                field: "cache".to_string(),
                reason: format!("failed to read derived cache file: {err}"),
            })?;
        let cached: CachedPage =
            serde_json::from_slice(&derived_bytes).map_err(|err| EgroupError::InvalidInput {
                field: "cache".to_string(),
                reason: format!("corrupt derived cache JSON: {err}"),
            })?;

        let raw_rel = cached
            .raw_rel_path
            .as_deref()
            .ok_or_else(|| EgroupError::InvalidInput {
                field: "cache".to_string(),
                reason: "derived cache entry is missing raw_rel_path".to_string(),
            })?;
        let raw_path = validate_safe_path(disk_root, Path::new(raw_rel))?;
        let raw_bytes = std::fs::read(&raw_path).map_err(|err| EgroupError::InvalidInput {
            field: "cache".to_string(),
            reason: format!("missing or unreadable raw cache file: {err}"),
        })?;

        let actual_sha256 = sha256_hex(&raw_bytes);
        if actual_sha256 != cached.sha256 || raw_bytes.len() != cached.byte_len {
            return Err(EgroupError::InvalidInput {
                field: "cache".to_string(),
                reason: format!(
                    "raw cache SHA256 integrity mismatch (expected {}, got {actual_sha256})",
                    cached.sha256
                ),
            });
        }

        self.memory.insert(key.clone(), cached.clone()).await;
        Ok(Some(cached))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn put_success(
        &self,
        spec: &OperationSpec,
        key: &CacheKey,
        sanitized_params: &BTreeMap<String, String>,
        page: &ApiPage,
        raw_bytes: &[u8],
        http_status: u16,
        redacted_url: &str,
        fetched_at_utc: &str,
        secrets: &[&SecretString],
    ) -> Result<CachedPage> {
        let sha256 = sha256_hex(raw_bytes);
        let safe_redacted_url = redact_secrets(redacted_url, secrets);

        let mut safe_params = BTreeMap::new();
        for (k, v) in sanitized_params {
            if k.eq_ignore_ascii_case("serviceKey") || k.eq_ignore_ascii_case("crtfc_key") {
                continue;
            }
            safe_params.insert(k.clone(), redact_secrets(v, secrets));
        }

        let (raw_rel_path, derived_rel_path) = if self.disk_root.is_some() {
            (
                Some(format!("raw/{}/{}.xml", spec.operation_path, sha256)),
                Some(format!(
                    "derived/{}/{}.json",
                    spec.operation_path,
                    key.key_hash()
                )),
            )
        } else {
            (None, None)
        };

        let cached = CachedPage {
            page: page.clone(),
            http_status,
            sha256: sha256.clone(),
            byte_len: raw_bytes.len(),
            redacted_url: safe_redacted_url.clone(),
            fetched_at_utc: fetched_at_utc.to_string(),
            raw_rel_path: raw_rel_path.clone(),
            derived_rel_path: derived_rel_path.clone(),
        };

        if let Some(disk_root) = &self.disk_root {
            std::fs::create_dir_all(disk_root).map_err(|err| EgroupError::InvalidInput {
                field: "cache_dir".to_string(),
                reason: format!("failed to initialize cache directory: {err}"),
            })?;

            let raw_rel = raw_rel_path.as_deref().expect("raw_rel_path present");
            let derived_rel = derived_rel_path
                .as_deref()
                .expect("derived_rel_path present");

            let raw_path = validate_safe_path(disk_root, Path::new(raw_rel))?;
            if let Some(parent) = raw_path.parent() {
                std::fs::create_dir_all(parent).map_err(|err| EgroupError::InvalidInput {
                    field: "cache_dir".to_string(),
                    reason: format!("failed to create raw cache directory: {err}"),
                })?;
            }
            if !raw_path.exists() {
                std::fs::write(&raw_path, raw_bytes).map_err(|err| EgroupError::InvalidInput {
                    field: "cache_dir".to_string(),
                    reason: format!("failed to write raw cache file: {err}"),
                })?;
            }

            let derived_path = validate_safe_path(disk_root, Path::new(derived_rel))?;
            if let Some(parent) = derived_path.parent() {
                std::fs::create_dir_all(parent).map_err(|err| EgroupError::InvalidInput {
                    field: "cache_dir".to_string(),
                    reason: format!("failed to create derived cache directory: {err}"),
                })?;
            }
            let derived_json =
                serde_json::to_vec_pretty(&cached).map_err(|err| EgroupError::InvalidInput {
                    field: "cache".to_string(),
                    reason: format!("failed to serialize derived cache entry: {err}"),
                })?;
            std::fs::write(&derived_path, &derived_json).map_err(|err| {
                EgroupError::InvalidInput {
                    field: "cache_dir".to_string(),
                    reason: format!("failed to write derived cache file: {err}"),
                }
            })?;

            let num_of_rows = page.header.num_of_rows.unwrap_or_else(|| {
                safe_params
                    .get("numOfRows")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0)
            });

            let manifest_entry = ManifestEntry {
                sha256,
                fetched_at_utc: fetched_at_utc.to_string(),
                operation: spec.id,
                data_id: spec.data_id.to_string(),
                page_no: key.page_no,
                num_of_rows,
                http_status,
                total_count: page.header.total_count,
                byte_len: raw_bytes.len(),
                raw_rel_path: raw_rel.to_string(),
                derived_rel_path: derived_rel.to_string(),
                redacted_url: safe_redacted_url,
                query_params: safe_params,
            };

            let mut manifest_val =
                serde_json::to_value(&manifest_entry).map_err(|err| EgroupError::InvalidInput {
                    field: "manifest".to_string(),
                    reason: format!("failed to serialize manifest entry: {err}"),
                })?;
            redact_json_value(&mut manifest_val, secrets);
            let safe_line =
                serde_json::to_string(&manifest_val).map_err(|err| EgroupError::InvalidInput {
                    field: "manifest".to_string(),
                    reason: format!("failed to serialize manifest entry: {err}"),
                })?;

            let manifest_path = validate_safe_path(disk_root, Path::new("manifest.jsonl"))?;
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&manifest_path)
                .map_err(|err| EgroupError::InvalidInput {
                    field: "manifest".to_string(),
                    reason: format!("failed to open manifest.jsonl: {err}"),
                })?;
            writeln!(file, "{safe_line}").map_err(|err| EgroupError::InvalidInput {
                field: "manifest".to_string(),
                reason: format!("failed to append manifest.jsonl: {err}"),
            })?;
        }

        self.memory.insert(key.clone(), cached.clone()).await;
        Ok(cached)
    }
}
