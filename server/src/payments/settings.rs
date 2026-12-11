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
    collections::BTreeMap,
    fs::{self, File},
    io::{BufReader, ErrorKind, Read},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const EMPTY_VERSION: &str = "0";
const MAX_SETTINGS_SIZE: u64 = 256 * 1024;

fn valid_environment(environment: &str) -> bool {
    matches!(environment, "staging" | "production")
}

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
    profiles: BTreeMap<String, Profile>,
}

#[derive(Serialize, Deserialize)]
struct Profile {
    // Preserve reconciliation and late webhooks when the merchant pauses new orders.
    activated: bool,
    store_id: String,
    client_id: String,
    client_secret: String,
    webhook_public_key: String,
}

impl Profile {
    fn config(&self, environment: &str) -> Result<TeyaConfig, String> {
        TeyaConfig::new(
            environment,
            self.store_id.clone(),
            self.client_id.clone(),
            self.client_secret.clone(),
            vec![parse_public_key(&self.webhook_public_key)?],
        )
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SettingsFile {
    Current(Stored),
    Legacy {
        version: String,
        environment: String,
        enabled: bool,
        #[serde(flatten)]
        profile: Profile,
    },
}

impl SettingsFile {
    fn into_stored(self) -> Stored {
        match self {
            Self::Current(saved) => saved,
            Self::Legacy {
                version,
                environment,
                enabled,
                profile,
            } => Stored {
                version,
                enabled,
                profiles: BTreeMap::from([(environment.clone(), profile)]),
                environment,
            },
        }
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
        if !valid_environment(environment)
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
            for (environment, profile) in &saved.profiles {
                profile.config(environment)?;
            }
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
        if !meta.is_file()
            || meta.permissions().mode() & 0o077 != 0
            || meta.len() > MAX_SETTINGS_SIZE
        {
            return Err(storage_error());
        }
        let file = File::open(path).map_err(|_| storage_error())?;
        let saved: SettingsFile =
            serde_json::from_reader(BufReader::new(file.take(MAX_SETTINGS_SIZE)))
                .map_err(|_| storage_error())?;
        let saved = saved.into_stored();
        let selected = saved
            .profiles
            .get(&saved.environment)
            .ok_or_else(storage_error)?;
        if saved.profiles.keys().any(|env| !valid_environment(env))
            || (saved.enabled && !selected.activated)
        {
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
    pub(super) configs: Vec<TeyaConfig>,
    checkout_environment: Option<String>,
}

impl Gateway {
    pub(super) fn checkout(self) -> Option<TeyaConfig> {
        let environment = self.checkout_environment?;
        self.configs
            .into_iter()
            .find(|config| config.environment == environment)
    }
}

pub(super) fn gateway(config: &Config) -> ApiResult<Gateway> {
    if let Some(store) = &config.teya_admin {
        return match store.read()? {
            Some(saved) => saved.gateway(),
            None => Ok(Gateway {
                configs: vec![],
                checkout_environment: None,
            }),
        };
    }
    Ok(Gateway {
        configs: config.teya.clone().into_iter().collect(),
        checkout_environment: config.teya.as_ref().map(|c| c.environment.clone()),
    })
}

impl Stored {
    fn gateway(&self) -> ApiResult<Gateway> {
        let configs = self
            .profiles
            .iter()
            .filter(|(_, profile)| profile.activated)
            .map(|(environment, profile)| profile.config(environment))
            .collect::<Result<_, _>>()
            .map_err(|_| storage_error())?;
        Ok(Gateway {
            configs,
            checkout_environment: self.enabled.then(|| self.environment.clone()),
        })
    }
}

pub fn checkout_enabled(config: &Config) -> bool {
    checkout_environment(config).is_some()
}

pub fn checkout_environment(config: &Config) -> Option<String> {
    match gateway(config) {
        Ok(gateway) => gateway.checkout_environment,
        Err(_) => {
            tracing::error!("Teya settings unavailable");
            None
        }
    }
}

async fn has_attempts(
    conn: &mut sqlx::PgConnection,
    environment: &str,
    store_id: &str,
) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM payment_attempts WHERE environment=$1 AND store_id=$2)",
    )
    .bind(environment)
    .bind(store_id)
    .fetch_one(conn)
    .await?)
}

async fn status(state: &AppState, saved: Option<&Stored>) -> ApiResult<Json<serde_json::Value>> {
    #[derive(Serialize, Default)]
    struct ProfileStatus<'a> {
        store_id: &'a str,
        client_id: &'a str,
        configured: bool,
        store_locked: bool,
    }

    let managed = state.config.teya_admin.as_ref();
    let legacy = state.config.teya.as_ref().filter(|_| managed.is_none());
    let environment = saved
        .map(|s| s.environment.as_str())
        .or_else(|| managed.map(|s| s.environment.as_str()))
        .or_else(|| legacy.map(|c| c.environment.as_str()));
    let enabled = saved.is_some_and(|s| s.enabled) || legacy.is_some();
    let mut profiles = BTreeMap::new();
    if let Some(saved) = saved {
        for (env, profile) in &saved.profiles {
            let active = enabled && *env == saved.environment;
            let store_locked = active
                || (profile.activated
                    && has_attempts(&mut *state.pool.acquire().await?, env, &profile.store_id)
                        .await?);
            profiles.insert(
                env.as_str(),
                ProfileStatus {
                    store_id: &profile.store_id,
                    client_id: &profile.client_id,
                    configured: true,
                    store_locked,
                },
            );
        }
    } else if let Some(config) = legacy {
        profiles.insert(
            config.environment.as_str(),
            ProfileStatus {
                store_id: &config.store_id,
                client_id: &config.client_id,
                configured: true,
                store_locked: true,
            },
        );
    }
    let empty = ProfileStatus::default();
    let selected = environment
        .and_then(|env| profiles.get(env))
        .unwrap_or(&empty);
    Ok(Json(serde_json::json!({
        "environment": environment,
        "profiles": profiles,
        "configured": selected.configured,
        "managed": managed.is_some(),
        "enabled": enabled,
        "store_locked": selected.store_locked,
        "store_id": selected.store_id,
        "client_id": selected.client_id,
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
    environment: Option<String>,
    store_id: String,
    client_id: String,
    client_secret: String,
    webhook_public_key: String,
    enabled: bool,
}

impl Input {
    fn selected_environment<'a>(
        &'a self,
        old: Option<&'a Stored>,
        store: &'a AdminStore,
    ) -> ApiResult<&'a str> {
        let environment = self
            .environment
            .as_deref()
            .or_else(|| old.map(|s| s.environment.as_str()))
            .unwrap_or(&store.environment);
        if !valid_environment(environment) {
            return Err(ApiError::bad_request(
                "Prostředí Teya musí být staging nebo production.",
            ));
        }
        Ok(environment)
    }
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
    let environment = input.selected_environment(current.as_ref(), store)?;
    let replaced_store = current
        .as_ref()
        .and_then(|s| s.profiles.get(environment))
        .filter(|s| s.activated && s.store_id != input.store_id.trim())
        .map(|s| s.store_id.clone());
    let saved = validated_update(store, current, &input, |config| async move {
        access_token(&provider_client()?, &config).await.map_err(|_| ApiError::new(
            StatusCode::BAD_GATEWAY, "Přístup k Teya se nepodařilo ověřit. Zkontrolujte prostředí, Client ID, Client Secret a oprávnění. Změny nebyly uloženy.",
        ))?;
        Ok(())
    }).await?;
    // Serialize the settings replacement with checkout's shared lock. Keep provider
    // calls outside this transaction so checkouts can continue during OAuth validation.
    let mut tx = state.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('brunch:teya-store', 0))")
        .execute(&mut *tx)
        .await?;
    if let Some(store_id) = replaced_store
        && has_attempts(&mut tx, &saved.environment, &store_id).await?
    {
        return Err(ApiError::conflict(
            "Store ID už je spojené s platebními pokusy a nelze je změnit.",
        ));
    }
    store.save(&input.version, &saved)?;
    tx.commit().await?;
    status(&state, Some(&saved)).await
}

async fn validated_update<F>(
    store: &AdminStore,
    previous: Option<Stored>,
    input: &Input,
    validate_access: impl FnOnce(TeyaConfig) -> F,
) -> ApiResult<Stored>
where
    F: Future<Output = ApiResult<()>>,
{
    let (saved, verify_access) = prepare_update(store, previous, input)?;
    let config = saved.profiles[&saved.environment]
        .config(&saved.environment)
        .map_err(ApiError::bad_request)?;
    if verify_access {
        validate_access(config).await?;
    }
    Ok(saved)
}

fn prepare_update(
    store: &AdminStore,
    previous: Option<Stored>,
    input: &Input,
) -> ApiResult<(Stored, bool)> {
    let environment = input
        .selected_environment(previous.as_ref(), store)?
        .to_owned();
    let was_enabled = previous
        .as_ref()
        .is_some_and(|s| s.enabled && s.environment == environment);
    let mut profiles = previous.map(|s| s.profiles).unwrap_or_default();
    let old = profiles.get(&environment);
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
    if old.is_some_and(|s| s.activated && s.store_id != store_id && (was_enabled || input.enabled))
    {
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
    let public_key = match input.webhook_public_key.trim() {
        "" => same_store
            .map(|s| s.webhook_public_key.as_str())
            .unwrap_or_default(),
        key => key,
    };
    if public_key.is_empty() || public_key.len() > 8192 {
        return Err(ApiError::bad_request(
            "Vložte veřejný RSA klíč registrovaného webhooku ve formátu Base64 nebo PEM.",
        ));
    }
    let credentials_changed =
        old.is_none_or(|s| s.client_id != client_id || s.client_secret != secret);
    let verify_access = (input.enabled && !was_enabled) || (activated && credentials_changed);
    profiles.insert(
        environment.clone(),
        Profile {
            activated: activated || input.enabled,
            store_id: store_id.to_owned(),
            client_id: client_id.to_owned(),
            client_secret: secret.to_owned(),
            webhook_public_key: public_key.to_owned(),
        },
    );
    Ok((
        Stored {
            version: Uuid::new_v4().to_string(),
            enabled: input.enabled,
            environment,
            profiles,
        },
        verify_access,
    ))
}
