//! Merchant credentials live in a private persistent directory, apart from the shop database.
#[cfg(test)]
mod tests;

use super::{TeyaConfig, access_token, parse_public_key, provider_client};
use crate::{ApiError, ApiResult, AppState, Config, auth};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufReader, ErrorKind, Read},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const EMPTY_VERSION: &str = "0";

#[derive(Clone)]
pub struct AdminStore {
    directory: PathBuf,
    environment: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: String,
    environment: String,
    enabled: bool,
    // Preserve reconciliation and late webhooks when the merchant pauses new orders.
    activated: bool,
    store_id: String,
    client_id: String,
    client_secret: String,
    webhook_public_key: String,
}

impl Stored {
    fn config(&self) -> Result<TeyaConfig, String> {
        TeyaConfig::new(
            &self.environment,
            self.store_id.clone(),
            self.client_id.clone(),
            self.client_secret.clone(),
            vec![parse_public_key(&self.webhook_public_key)?],
        )
    }
}

fn storage_error() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Soukromé úložiště nastavení Teya není dostupné.",
    )
}

impl AdminStore {
    pub fn open(directory: &Path, environment: &str) -> Result<Self, String> {
        let info =
            fs::symlink_metadata(directory).map_err(|_| "Nelze otevřít adresář nastavení Teya.")?;
        if !matches!(environment, "staging" | "production")
            || !directory.is_absolute()
            || !info.is_dir()
            || info.permissions().mode() & 0o777 != 0o700
        {
            return Err("Nastavení Teya vyžaduje soukromý adresář s oprávněním 0700 a prostředí staging nebo production.".into());
        }
        let store = Self {
            directory: directory.to_owned(),
            environment: environment.to_owned(),
        };
        if let Some(saved) = store.read().map_err(|e| e.message)? {
            saved.config()?;
        }
        Ok(store)
    }

    fn read(&self) -> ApiResult<Option<Stored>> {
        let path = self.directory.join("settings.json");
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(storage_error()),
        };
        if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 || meta.len() > 64 * 1024 {
            return Err(storage_error());
        }
        let file = File::open(path).map_err(|_| storage_error())?;
        let saved: Stored = serde_json::from_reader(BufReader::new(file.take(64 * 1024)))
            .map_err(|_| storage_error())?;
        if saved.environment != self.environment || (saved.enabled && !saved.activated) {
            return Err(storage_error());
        }
        Ok(Some(saved))
    }

    fn save(&self, expected: &str, value: &Stored) -> ApiResult<()> {
        // Each replacement is atomic. Serialize the version check with the rename even
        // when an old container and its replacement briefly share this volume.
        let directory = File::open(&self.directory).map_err(|_| storage_error())?;
        directory.lock().map_err(|_| storage_error())?;
        check_version(self.read()?.as_ref(), expected)?;
        let mut temp = NamedTempFile::new_in(&self.directory).map_err(|_| storage_error())?;
        serde_json::to_writer(temp.as_file_mut(), value).map_err(|_| storage_error())?;
        temp.as_file().sync_all().map_err(|_| storage_error())?;
        temp.persist(self.directory.join("settings.json"))
            .map_err(|_| storage_error())?;
        directory.sync_all().map_err(|_| storage_error())
    }
}

fn check_version(saved: Option<&Stored>, expected: &str) -> ApiResult<()> {
    if saved.map_or(EMPTY_VERSION, |s| s.version.as_str()) != expected {
        return Err(ApiError::conflict(
            "Nastavení Teya mezitím změnil jiný správce. Načtěte je znovu.",
        ));
    }
    Ok(())
}

pub(super) struct Gateway {
    pub(super) config: Option<TeyaConfig>,
    enabled: bool,
}

impl Gateway {
    pub(super) fn checkout(self) -> Option<TeyaConfig> {
        self.config.filter(|_| self.enabled)
    }
}

pub(super) fn gateway(config: &Config) -> ApiResult<Gateway> {
    if let Some(store) = &config.teya_admin {
        let saved = store.read()?;
        let enabled = saved.as_ref().is_some_and(|s| s.enabled);
        let config = saved
            .filter(|s| s.activated)
            .map(|s| s.config())
            .transpose()
            .map_err(|_| storage_error())?;
        Ok(Gateway { config, enabled })
    } else {
        Ok(Gateway {
            config: config.teya.clone(),
            enabled: config.teya.is_some(),
        })
    }
}

pub fn checkout_enabled(config: &Config) -> bool {
    match gateway(config) {
        Ok(gateway) => gateway.enabled,
        Err(_) => {
            tracing::error!("Teya settings unavailable");
            false
        }
    }
}

async fn has_attempts(conn: &mut sqlx::PgConnection, saved: &Stored) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM payment_attempts WHERE environment=$1 AND store_id=$2)",
    )
    .bind(&saved.environment)
    .bind(&saved.store_id)
    .fetch_one(conn)
    .await?)
}

async fn status(state: &AppState, saved: Option<&Stored>) -> ApiResult<Json<serde_json::Value>> {
    let legacy = state.config.teya.as_ref();
    let managed = state.config.teya_admin.as_ref();
    let enabled = saved.is_some_and(|s| s.enabled) || legacy.is_some();
    let store_locked = if let Some(s) = saved.filter(|s| s.activated && !s.enabled) {
        has_attempts(&mut *state.pool.acquire().await?, s).await?
    } else {
        enabled
    };
    Ok(Json(serde_json::json!({
        "environment": managed.map(|s| s.environment.as_str()).or_else(|| legacy.map(|s| s.environment.as_str())),
        "configured": saved.is_some() || legacy.is_some(),
        "managed": managed.is_some(),
        "enabled": enabled,
        "store_locked": store_locked,
        "store_id": saved.map(|s| s.store_id.as_str()).or_else(|| legacy.map(|s| s.store_id.as_str())).unwrap_or_default(),
        "client_id": saved.map(|s| s.client_id.as_str()).or_else(|| legacy.map(|s| s.client_id.as_str())).unwrap_or_default(),
        "version": saved.map_or(EMPTY_VERSION, |s| s.version.as_str()),
        "webhook_url": format!("{}/api/payments/teya/webhook", state.config.public_url),
    })))
}

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/admin/teya-settings",
        get(get_settings).put(update_settings),
    )
}

async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    auth::require_admin(&state, &headers).await?;
    let saved = state
        .config
        .teya_admin
        .as_ref()
        .map(AdminStore::read)
        .transpose()?
        .flatten();
    status(&state, saved.as_ref()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    version: String,
    store_id: String,
    client_id: String,
    client_secret: String,
    webhook_public_key: String,
    enabled: bool,
}

async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Input>,
) -> ApiResult<Json<serde_json::Value>> {
    auth::require_admin(&state, &headers).await?;
    let store = state.config.teya_admin.as_ref().ok_or_else(|| {
        ApiError::conflict("Na tomto serveru se údaje Teya nastavují při nasazení.")
    })?;
    let current = store.read()?;
    check_version(current.as_ref(), &input.version)?;
    // Pair with the shared lock in enqueue_configured. A checkout that already selected
    // this store must either commit first or see the disabled gateway and roll back.
    let mut store_switch = None;
    if let Some(old) = current
        .as_ref()
        .filter(|s| s.activated && s.store_id != input.store_id.trim())
    {
        let mut tx = state.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('brunch:teya-store', 0))")
            .execute(&mut *tx)
            .await?;
        if has_attempts(&mut tx, old).await? {
            return Err(ApiError::conflict(
                "Store ID už je spojené s platebními pokusy a nelze je změnit.",
            ));
        }
        store_switch = Some(tx);
    }
    let saved = update(store, &input, |config| async move {
        access_token(&provider_client()?, &config).await.map_err(|_| ApiError::new(
            StatusCode::BAD_GATEWAY, "Přístup k Teya se nepodařilo ověřit. Zkontrolujte prostředí, Client ID, Client Secret a oprávnění. Změny nebyly uloženy.",
        ))?;
        Ok(())
    }).await?;
    if let Some(guard) = store_switch {
        guard.commit().await?;
    }
    status(&state, Some(&saved)).await
}

async fn update<F>(
    store: &AdminStore,
    input: &Input,
    validate_access: impl FnOnce(TeyaConfig) -> F,
) -> ApiResult<Stored>
where
    F: Future<Output = ApiResult<()>>,
{
    let previous = store.read()?;
    check_version(previous.as_ref(), &input.version)?;
    let (saved, verify_access) = prepare_update(store, previous.as_ref(), input)?;
    let config = saved.config().map_err(ApiError::bad_request)?;
    if verify_access {
        validate_access(config).await?;
    }
    store.save(&input.version, &saved)?;
    Ok(saved)
}

fn prepare_update(
    store: &AdminStore,
    old: Option<&Stored>,
    input: &Input,
) -> ApiResult<(Stored, bool)> {
    let store_id = input.store_id.trim();
    let client_id = input.client_id.trim();
    if [store_id, client_id]
        .iter()
        .any(|id| id.is_empty() || id.len() > 512 || !id.bytes().all(|c| c.is_ascii_graphic()))
    {
        return Err(ApiError::bad_request(
            "Vyplňte platné Store ID a Client ID z Teya.",
        ));
    }
    let same_store = old.filter(|s| s.store_id == store_id);
    let activated = same_store.is_some_and(|s| s.activated);
    if old.is_some_and(|s| s.activated && s.store_id != store_id && (s.enabled || input.enabled)) {
        return Err(ApiError::conflict(
            "Před změnou Store ID vypněte online platby a uložte nové údaje s vypnutou bránou.",
        ));
    }
    let secret = match input.client_secret.trim() {
        "" => same_store
            .filter(|s| s.client_id == client_id)
            .map(|s| s.client_secret.as_str())
            .unwrap_or_default(),
        secret => secret,
    };
    if secret.is_empty() || secret.len() > 8192 || secret.chars().any(char::is_control) {
        return Err(ApiError::bad_request(
            "Zadejte Client Secret pro zvolené Client ID.",
        ));
    }
    let pem = match input.webhook_public_key.trim() {
        "" => same_store
            .map(|s| s.webhook_public_key.as_str())
            .unwrap_or_default(),
        pem => pem,
    };
    if pem.is_empty() || pem.len() > 8192 {
        return Err(ApiError::bad_request(
            "Vložte veřejný RSA klíč registrovaného webhooku ve formátu PEM.",
        ));
    }
    let was_enabled = old.is_some_and(|s| s.enabled);
    let credentials_changed =
        old.is_none_or(|s| s.client_id != client_id || s.client_secret != secret);
    let verify_access = (input.enabled && !was_enabled) || (activated && credentials_changed);
    Ok((
        Stored {
            environment: store.environment.clone(),
            version: Uuid::new_v4().to_string(),
            enabled: input.enabled,
            activated: activated || input.enabled,
            store_id: store_id.to_owned(),
            client_id: client_id.to_owned(),
            client_secret: secret.to_owned(),
            webhook_public_key: pem.to_owned(),
        },
        verify_access,
    ))
}
