use super::smtp_store::{INITIAL_VERSION, SmtpProfile, SmtpStore};
use crate::{ApiError, ApiResult, AppState, Config, auth, config::AppEnvironment};
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use lettre::{
    AsyncSmtpTransport, Tokio1Executor,
    transport::smtp::{
        Error as SmtpError,
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{error::Error, io, net::IpAddr, time::Duration};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/mail/smtp", get(get_settings).put(save))
        .route("/api/admin/mail/smtp/test", post(test))
}

fn store(config: &Config) -> Option<&SmtpStore> {
    match config.app_env {
        AppEnvironment::Preview => None,
        _ => config.smtp_admin.as_ref(),
    }
}

pub(super) fn stored_profile(config: &Config) -> ApiResult<Option<(String, SmtpProfile)>> {
    match store(config) {
        Some(store) => store.read(),
        None => Ok(None),
    }
}

fn active_profile(config: &Config) -> ApiResult<(String, SmtpProfile)> {
    Ok(stored_profile(config)?.unwrap_or_else(|| {
        (
            INITIAL_VERSION.into(),
            SmtpProfile {
                host: config.smtp_host.clone(),
                port: config.smtp_port,
                username: config.smtp_username.clone().unwrap_or_default(),
                password: config.smtp_password.clone().unwrap_or_default(),
            },
        )
    }))
}

#[derive(Serialize)]
struct Settings {
    host: String,
    port: u16,
    username: String,
    has_password: bool,
    can_reuse_password: bool,
    version: String,
    editable: bool,
}

impl Settings {
    fn new((version, profile): (String, SmtpProfile), config: &Config) -> Self {
        Self {
            can_reuse_password: !profile.password.is_empty()
                && compatible_tls(&version, profile.port, config),
            host: profile.host,
            port: profile.port,
            username: profile.username,
            has_password: !profile.password.is_empty(),
            version,
            editable: store(config).is_some(),
        }
    }
}

async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Settings>> {
    auth::require_admin(&state, &headers).await?;
    let active = active_profile(&state.config)?;
    Ok(Json(Settings::new(active, &state.config)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    host: String,
    port: u16,
    username: String,
    password: Option<String>,
    version: String,
}

// Environment SMTP uses STARTTLS when enabled, even on a nonstandard port.
fn compatible_tls(version: &str, port: u16, config: &Config) -> bool {
    version != INITIAL_VERSION || (config.smtp_tls && port == 587)
}

impl Input {
    fn profile(self, config: &Config) -> ApiResult<SmtpProfile> {
        let (version, current) = active_profile(config)?;
        if self.version != version {
            return Err(ApiError::conflict(
                "Nastavení SMTP se mezitím změnilo. Načtěte ho znovu.",
            ));
        }
        let host = self.host.trim().to_ascii_lowercase();
        if host.is_empty()
            || host.len() > 253
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            || !config.app_env.allows_email_domain(&host)
        {
            return Err(ApiError::bad_request(
                "Zadejte název SMTP serveru svého poskytovatele.",
            ));
        }
        if !matches!(self.port, 587 | 465) {
            return Err(ApiError::bad_request(
                "Použijte port 587 pro STARTTLS nebo 465 pro TLS.",
            ));
        }
        let username = self.username.trim();
        if username.is_empty() || username.len() > 512 || self.username.contains(char::is_control) {
            return Err(ApiError::bad_request(
                "Zadejte přihlašovací jméno pro SMTP.",
            ));
        }
        let mut password = self.password.unwrap_or_default();
        if password.is_empty()
            && compatible_tls(&version, self.port, config)
            && host.eq_ignore_ascii_case(&current.host)
            && self.port == current.port
            && username == current.username
        {
            password = current.password;
        }
        if password.is_empty() || password.len() > 8192 || password.contains(char::is_control) {
            return Err(ApiError::bad_request("Zadejte heslo k tomuto SMTP účtu."));
        }
        Ok(SmtpProfile {
            host,
            port: self.port,
            username: username.to_owned(),
            password,
        })
    }
}

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(addr) => crate::config::public_ipv4(&addr.to_string()),
        IpAddr::V6(addr) => {
            let [first, second, ..] = addr.segments();
            // Global unicast, excluding special-purpose, documentation and 6to4 ranges.
            (0x2000..0x4000).contains(&first)
                && !(first == 0x2001 && (second < 0x0200 || second == 0x0db8))
                && first != 0x2002
                && !(first == 0x3fff && second < 0x1000)
        }
    }
}

fn connection_error() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "Připojení k SMTP se nepodařilo ověřit. Zkontrolujte server, port, přihlašovací jméno a heslo.",
    )
}

fn timeout_error() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "SMTP server neodpověděl včas. Zkontrolujte server a port a zkuste ověření znovu.",
    )
}

fn probe_error(error: SmtpError) -> ApiError {
    if error.is_timeout() {
        return timeout_error();
    }
    if matches!(error.status().map(u16::from), Some(534 | 535)) {
        return ApiError::new(
            StatusCode::BAD_GATEWAY,
            "SMTP server odmítl přihlášení. Zkontrolujte přihlašovací jméno a heslo ke schránce.",
        );
    }
    // Rustls certificate and handshake failures may be nested inside a Lettre connection error.
    let mut cause = error.source();
    while let Some(source) = cause {
        if source
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::InvalidData)
        {
            break;
        }
        cause = source.source();
    }
    if cause.is_some() || error.is_tls() {
        return ApiError::new(
            StatusCode::BAD_GATEWAY,
            "Zabezpečené spojení TLS se nepodařilo navázat. Zkontrolujte název SMTP serveru, jeho certifikát a port.",
        );
    }
    if error.is_client() {
        return ApiError::new(
            StatusCode::BAD_GATEWAY,
            "SMTP server nepodporuje požadované zabezpečení nebo způsob přihlášení. Ověřte server a port pro odchozí poštu.",
        );
    }
    connection_error()
}

pub(super) async fn secure_transport(
    profile: &SmtpProfile,
    env: AppEnvironment,
) -> ApiResult<AsyncSmtpTransport<Tokio1Executor>> {
    // Pin an allowed DNS result for this connection while checking TLS against the hostname.
    let addresses = tokio::net::lookup_host((profile.host.as_str(), profile.port))
        .await
        .map_err(|_| connection_error())?;
    let address = addresses
        .map(|a| a.ip())
        .filter(|ip| env.is_development() || public_address(*ip))
        .min_by_key(|ip| ip.is_ipv6())
        .ok_or_else(connection_error)?;
    let parameters = TlsParameters::new(profile.host.clone()).map_err(probe_error)?;
    let tls = match profile.port {
        587 => Tls::Required(parameters),
        465 => Tls::Wrapper(parameters),
        _ => return Err(connection_error()),
    };
    Ok(
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(address.to_string())
            .port(profile.port)
            .tls(tls)
            .timeout(Some(PROBE_TIMEOUT))
            .credentials(Credentials::new(
                profile.username.clone(),
                profile.password.clone(),
            ))
            .build(),
    )
}

async fn verify<'a>(
    state: &'a AppState,
    headers: &HeaderMap,
    input: Result<Json<Input>, JsonRejection>,
) -> ApiResult<(&'a SmtpStore, String, SmtpProfile)> {
    auth::require_admin(state, headers).await?;
    let store = store(&state.config)
        .ok_or_else(|| ApiError::conflict("Úprava SMTP není v tomto prostředí dostupná."))?;
    let Json(input) = input.map_err(|_| ApiError::bad_request("Zkontrolujte údaje pro SMTP."))?;
    let version = input.version.clone();
    let profile = input.profile(&state.config)?;
    let probe = async {
        secure_transport(&profile, state.config.app_env)
            .await?
            .test_connection()
            .await
            .map_err(probe_error)
    };
    if !tokio::time::timeout(PROBE_TIMEOUT, probe)
        .await
        .map_err(|_| timeout_error())??
    {
        return Err(connection_error());
    }
    Ok((store, version, profile))
}

async fn test(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<Input>, JsonRejection>,
) -> ApiResult<Json<serde_json::Value>> {
    verify(&state, &headers, input).await?;
    Ok(Json(json!({"ok":true})))
}

async fn save(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<Input>, JsonRejection>,
) -> ApiResult<Json<Settings>> {
    let (store, version, profile) = verify(&state, &headers, input).await?;
    let version = store.save(&version, &profile)?;
    Ok(Json(Settings::new((version, profile), &state.config)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            app_env: AppEnvironment::Development,
            trust_caddy_client_ip: false,
            payment_timeout_minutes: 60,
            teya_admin: None,
            teya: None,
            database_url: String::new(),
            bind: "127.0.0.1:0".parse().unwrap(),
            public_url: "http://localhost".into(),
            order_email: "orders@example.test".into(),
            smtp_host: "smtp.example.test".into(),
            smtp_port: 587,
            smtp_username: Some("shop@example.test".into()),
            smtp_password: Some("first-fixture-password".into()),
            smtp_admin: None,
            smtp_from: "shop@example.test".into(),
            smtp_tls: true,
            secure_cookies: false,
            dist_dir: "dist".into(),
        }
    }

    fn input(host: &str, port: u16, username: &str) -> Input {
        Input {
            host: host.into(),
            port,
            username: username.into(),
            password: None,
            version: INITIAL_VERSION.into(),
        }
    }

    #[test]
    fn password_reuse_is_bound_to_smtp_host_port_username_and_tls() {
        let mut config = config();
        let host = "smtp.example.test";
        let user = "shop@example.test";
        assert_eq!(
            input(host, 587, user).profile(&config).unwrap().password,
            "first-fixture-password"
        );
        for changed in [
            input("different.example.test", 587, user),
            input(host, 465, user),
            input(host, 587, "different@example.test"),
        ] {
            assert!(changed.profile(&config).is_err());
        }
        config.smtp_port = 465;
        // The legacy deployment uses STARTTLS even on 465. The form uses implicit TLS on 465.
        assert!(input(host, 465, user).profile(&config).is_err());
        config.smtp_port = 587;
        config.smtp_tls = false;
        assert!(input(host, 587, user).profile(&config).is_err());
        let mut changed = input("different.example.test", 465, "new@example.test");
        changed.password = Some("replacement-fixture-password".into());
        assert_eq!(
            changed.profile(&config).unwrap().password,
            "replacement-fixture-password"
        );
    }

    #[test]
    fn public_settings_expose_password_flags_only() {
        let config = config();
        let current = Settings::new(active_profile(&config).unwrap(), &config);
        assert_eq!(
            serde_json::to_value(current).unwrap(),
            json!({
                "host":config.smtp_host, "port":587, "username":"shop@example.test",
                "has_password":true, "can_reuse_password":true, "version":"0", "editable":false
            })
        );
    }
}
