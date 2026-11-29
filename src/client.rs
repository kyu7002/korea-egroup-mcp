use crate::error::{EgroupError, Result};
use crate::registry::{FTC_API_BASE_URL, OperationSpec, build_endpoint_url};
use crate::security::{
    FTC_ALLOWED_HOSTS, OPENDART_ALLOWED_HOSTS, SecretString, is_exact_loopback, redact_secrets,
    validate_endpoint_url,
};
use reqwest::redirect::Policy;
use std::sync::Once;
use std::time::Duration;
use url::Url;

pub const OPENDART_API_BASE_URL: &str = "https://opendart.fss.or.kr/api";
pub const TEST_FTC_BASE_URL_ENV: &str = "EGROUP_TEST_FTC_BASE_URL";
pub const TEST_OPENDART_BASE_URL_ENV: &str = "EGROUP_TEST_OPENDART_BASE_URL";

static RUSTLS_PROVIDER_INIT: Once = Once::new();

fn ensure_rustls_provider() {
    RUSTLS_PROVIDER_INIT.call_once(|| {
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
    });
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub max_response_bytes: usize,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            max_response_bytes: 10 * 1024 * 1024, // 10 MiB
        }
    }
}

/// Explicit TLS backend selection for outbound HTTP/HTTPS clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsBackendKind {
    /// Pure-Rust `rustls` (`ring` crypto provider + `rustls-platform-verifier`), TLS >= 1.2.
    /// Default transport preserved for KFTC (`apis.data.go.kr`) and local loopback HTTP test clients.
    Rustls,
    /// Platform-native TLS (`native-tls`: Schannel on Windows, Security.framework on macOS,
    /// OpenSSL on Linux), TLS >= 1.2. Scoped strictly to OpenDART (`opendart.fss.or.kr`).
    NativeTls,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponsePayload {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct EgroupHttpClient {
    client: reqwest::Client,
    base_url: Url,
    allowed_hosts: Vec<String>,
    allow_http_loopback_for_tests: bool,
    max_response_bytes: usize,
    tls_backend: TlsBackendKind,
}

impl EgroupHttpClient {
    pub fn new_ftc(config: ClientConfig) -> Result<Self> {
        let base_url = Url::parse(FTC_API_BASE_URL).expect("valid static FTC base URL");
        Self::new_https_client_with_backend(
            base_url,
            FTC_ALLOWED_HOSTS,
            config,
            TlsBackendKind::Rustls,
        )
    }

    pub fn new_opendart(config: ClientConfig) -> Result<Self> {
        let base_url = Url::parse(OPENDART_API_BASE_URL).expect("valid static OpenDART base URL");
        Self::new_https_client_with_backend(
            base_url,
            OPENDART_ALLOWED_HOSTS,
            config,
            TlsBackendKind::NativeTls,
        )
    }

    pub fn ftc_from_env_or_default(config: ClientConfig) -> Result<Self> {
        #[cfg(feature = "test-loopback")]
        {
            Self::from_env_or_default_with_backend(
                TEST_FTC_BASE_URL_ENV,
                FTC_API_BASE_URL,
                FTC_ALLOWED_HOSTS,
                config,
                TlsBackendKind::Rustls,
                |name| std::env::var(name).ok(),
            )
        }
        #[cfg(not(feature = "test-loopback"))]
        {
            Self::new_ftc(config)
        }
    }

    pub fn opendart_from_env_or_default(config: ClientConfig) -> Result<Self> {
        #[cfg(feature = "test-loopback")]
        {
            Self::from_env_or_default_with_backend(
                TEST_OPENDART_BASE_URL_ENV,
                OPENDART_API_BASE_URL,
                OPENDART_ALLOWED_HOSTS,
                config,
                TlsBackendKind::NativeTls,
                |name| std::env::var(name).ok(),
            )
        }
        #[cfg(not(feature = "test-loopback"))]
        {
            Self::new_opendart(config)
        }
    }

    #[cfg(feature = "test-loopback")]
    pub fn from_env_or_default(
        env_var: &str,
        default_base_url: &str,
        allowed_hosts: &[&str],
        config: ClientConfig,
    ) -> Result<Self> {
        Self::from_env_or_default_with(env_var, default_base_url, allowed_hosts, config, |name| {
            std::env::var(name).ok()
        })
    }

    #[cfg(feature = "test-loopback")]
    pub fn from_env_or_default_with<F>(
        env_var: &str,
        default_base_url: &str,
        allowed_hosts: &[&str],
        config: ClientConfig,
        lookup: F,
    ) -> Result<Self>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let tls_backend = select_tls_backend_for_hosts(env_var, allowed_hosts);
        Self::from_env_or_default_with_backend(
            env_var,
            default_base_url,
            allowed_hosts,
            config,
            tls_backend,
            lookup,
        )
    }

    #[cfg(feature = "test-loopback")]
    fn from_env_or_default_with_backend<F>(
        env_var: &str,
        default_base_url: &str,
        allowed_hosts: &[&str],
        config: ClientConfig,
        tls_backend: TlsBackendKind,
        mut lookup: F,
    ) -> Result<Self>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let Some(raw) = lookup(env_var) else {
            let base_url = Url::parse(default_base_url).map_err(|e| EgroupError::InvalidInput {
                field: "base_url".to_string(),
                reason: format!("invalid default base URL: {e}"),
            })?;
            return Self::new_https_client_with_backend(
                base_url,
                allowed_hosts,
                config,
                tls_backend,
            );
        };

        if raw.bytes().any(|b| b == 0 || b == b'\r' || b == b'\n') {
            return Err(EgroupError::InvalidInput {
                field: env_var.to_string(),
                reason: "base URL contains forbidden control characters".to_string(),
            });
        }

        let trimmed = raw.trim();
        if trimmed.is_empty() {
            let base_url = Url::parse(default_base_url).map_err(|e| EgroupError::InvalidInput {
                field: "base_url".to_string(),
                reason: format!("invalid default base URL: {e}"),
            })?;
            return Self::new_https_client_with_backend(
                base_url,
                allowed_hosts,
                config,
                tls_backend,
            );
        }

        let parsed = Url::parse(trimmed).map_err(|e| EgroupError::InvalidInput {
            field: env_var.to_string(),
            reason: format!("invalid URL: {e}"),
        })?;

        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(EgroupError::DisallowedHost {
                host: parsed.host_str().unwrap_or_default().to_string(),
            });
        }

        match parsed.scheme() {
            "http" => {
                if !is_exact_loopback(&parsed) {
                    return Err(EgroupError::InsecureScheme);
                }
                Self::new_loopback_for_tests(parsed, config)
            }
            "https" => {
                Self::new_https_client_with_backend(parsed, allowed_hosts, config, tls_backend)
            }
            _ => Err(EgroupError::InsecureScheme),
        }
    }

    fn new_https_client_with_backend(
        base_url: Url,
        allowed_hosts: &[&str],
        config: ClientConfig,
        tls_backend: TlsBackendKind,
    ) -> Result<Self> {
        validate_endpoint_url(&base_url, allowed_hosts, false)?;

        let mut builder = reqwest::Client::builder()
            .https_only(true)
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .redirect(Policy::none())
            .connect_timeout(config.connect_timeout)
            .timeout(config.timeout)
            .user_agent(concat!("korea-egroup-mcp/", env!("CARGO_PKG_VERSION")));

        builder = match tls_backend {
            TlsBackendKind::Rustls => {
                ensure_rustls_provider();
                builder.tls_backend_rustls()
            }
            TlsBackendKind::NativeTls => builder.tls_backend_native(),
        };

        let client = builder
            .build()
            .map_err(|e| EgroupError::from_reqwest(e, &[]))?;

        Ok(Self {
            client,
            base_url,
            allowed_hosts: allowed_hosts.iter().map(|h| (*h).to_string()).collect(),
            allow_http_loopback_for_tests: false,
            max_response_bytes: config.max_response_bytes,
            tls_backend,
        })
    }

    /// Loopback-only HTTP client constructor strictly for integration testing against
    /// a local mock server bound to `127.0.0.1`, `[::1]`, or `localhost`.
    #[doc(hidden)]
    pub fn new_loopback_for_tests(base_url: Url, config: ClientConfig) -> Result<Self> {
        ensure_rustls_provider();
        if base_url.scheme() != "http" {
            return Err(EgroupError::InsecureScheme);
        }
        if !base_url.username().is_empty() || base_url.password().is_some() {
            return Err(EgroupError::DisallowedHost {
                host: base_url.host_str().unwrap_or_default().to_string(),
            });
        }
        if !is_exact_loopback(&base_url) {
            return Err(EgroupError::DisallowedHost {
                host: base_url.host_str().unwrap_or_default().to_string(),
            });
        }
        validate_endpoint_url(&base_url, &[], true)?;

        let host = base_url
            .host_str()
            .ok_or_else(|| EgroupError::DisallowedHost {
                host: String::new(),
            })?
            .to_string();

        let client = reqwest::Client::builder()
            .https_only(false)
            .tls_backend_rustls()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(config.connect_timeout)
            .timeout(config.timeout)
            .user_agent(concat!("korea-egroup-mcp-test/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| EgroupError::from_reqwest(e, &[]))?;

        Ok(Self {
            client,
            base_url,
            allowed_hosts: vec![host],
            allow_http_loopback_for_tests: true,
            max_response_bytes: config.max_response_bytes,
            tls_backend: TlsBackendKind::Rustls,
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    pub fn tls_backend(&self) -> TlsBackendKind {
        self.tls_backend
    }

    pub fn redacted_operation_url(
        &self,
        spec: &OperationSpec,
        params: &[(&str, String)],
    ) -> Result<String> {
        let mut url = build_endpoint_url(&self.base_url, spec)?;
        {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in params {
                pairs.append_pair(k, v);
            }
            pairs.append_pair(spec.service_key_param, "PLACEHOLDER");
        }
        Ok(redact_secrets(url.as_str(), &[]))
    }

    pub async fn fetch_operation(
        &self,
        spec: &OperationSpec,
        params: &[(&str, String)],
        api_key: &SecretString,
    ) -> Result<HttpResponsePayload> {
        let endpoint = build_endpoint_url(&self.base_url, spec)?;
        self.get_with_secret(&endpoint, params, Some((spec.service_key_param, api_key)))
            .await
    }

    pub async fn get_with_secret(
        &self,
        endpoint: &Url,
        query_params: &[(&str, String)],
        secret_param: Option<(&str, &SecretString)>,
    ) -> Result<HttpResponsePayload> {
        let host_refs: Vec<&str> = self.allowed_hosts.iter().map(String::as_str).collect();
        validate_endpoint_url(endpoint, &host_refs, self.allow_http_loopback_for_tests)?;

        if self.allow_http_loopback_for_tests {
            let same_scheme = endpoint.scheme() == self.base_url.scheme();
            let same_host = endpoint.host_str() == self.base_url.host_str();
            let same_port =
                endpoint.port_or_known_default() == self.base_url.port_or_known_default();
            if !(same_scheme && same_host && same_port) {
                return Err(EgroupError::DisallowedHost {
                    host: endpoint.host_str().unwrap_or_default().to_string(),
                });
            }
        }

        let mut req_url = endpoint.clone();
        let pre_encoded_secret =
            secret_param.filter(|(_, s)| is_pre_percent_encoded(s.expose_secret()));
        if !query_params.is_empty() || (secret_param.is_some() && pre_encoded_secret.is_none()) {
            let mut pairs = req_url.query_pairs_mut();
            for (k, v) in query_params {
                pairs.append_pair(k, v);
            }
            if let Some((key_name, secret)) = secret_param
                && pre_encoded_secret.is_none()
            {
                pairs.append_pair(key_name, secret.expose_secret());
            }
        }
        if let Some((key_name, secret)) = pre_encoded_secret {
            debug_assert!(
                key_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            );
            let raw_pair = format!("{key_name}={}", secret.expose_secret());
            let new_query = match req_url.query() {
                Some(existing) if !existing.is_empty() => format!("{existing}&{raw_pair}"),
                _ => raw_pair,
            };
            req_url.set_query(Some(&new_query));
        }

        let secret_slice: Vec<&SecretString> = secret_param.into_iter().map(|(_, s)| s).collect();

        let mut response = self
            .client
            .get(req_url)
            .send()
            .await
            .map_err(|err| EgroupError::from_reqwest(err, &secret_slice))?;

        let status = response.status();
        if status.is_redirection() {
            return Err(EgroupError::RedirectBlocked);
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);

        if let Some(content_len) = response.content_length()
            && content_len > self.max_response_bytes as u64
        {
            return Err(EgroupError::ResponseTooLarge {
                limit: self.max_response_bytes,
                actual: usize::try_from(content_len).unwrap_or(usize::MAX),
            });
        }

        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| EgroupError::from_reqwest(err, &secret_slice))?
        {
            let new_len = body.len().saturating_add(chunk.len());
            if new_len > self.max_response_bytes {
                return Err(EgroupError::ResponseTooLarge {
                    limit: self.max_response_bytes,
                    actual: new_len,
                });
            }
            body.extend_from_slice(&chunk);
        }

        Ok(HttpResponsePayload {
            status: status.as_u16(),
            content_type,
            body,
        })
    }
}

/// Returns `true` only when `value` is already a well-formed percent-encoded query token:
/// - Contains at least one valid `%XX` hex triplet
/// - Every `%` is immediately followed by two ASCII hex digits
/// - Every non-`%XX` byte is an RFC 3986 unreserved character (`A-Za-z0-9-._~`)
pub fn is_pre_percent_encoded(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut has_escape = false;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit()
            {
                return false;
            }
            has_escape = true;
            i += 3;
        } else {
            let b = bytes[i];
            if !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')) {
                return false;
            }
            i += 1;
        }
    }
    has_escape
}

#[cfg(feature = "test-loopback")]
fn select_tls_backend_for_hosts(env_var: &str, allowed_hosts: &[&str]) -> TlsBackendKind {
    if env_var == TEST_OPENDART_BASE_URL_ENV
        || (!allowed_hosts.is_empty()
            && allowed_hosts.iter().all(|host| {
                OPENDART_ALLOWED_HOSTS
                    .iter()
                    .any(|od| host.eq_ignore_ascii_case(od))
            }))
    {
        TlsBackendKind::NativeTls
    } else {
        TlsBackendKind::Rustls
    }
}
