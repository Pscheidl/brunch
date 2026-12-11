use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use rand::{SeedableRng, rngs::StdRng};
use rsa::{RsaPrivateKey, RsaPublicKey, pkcs8::EncodePublicKey};
use std::{os::unix::fs::OpenOptionsExt, sync::LazyLock};

static PUBLIC_KEY: LazyLock<RsaPublicKey> = LazyLock::new(|| {
    RsaPublicKey::from(&RsaPrivateKey::new(&mut StdRng::seed_from_u64(173), 2048).unwrap())
});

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
    let saved = validated_update(store, previous, input, validate_access).await?;
    store.save(&input.version, &saved)?;
    Ok(saved)
}

#[tokio::test]
async fn activation_requires_valid_oauth_and_reactivation_after_a_pause_checks_again() {
    let directory = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let store = AdminStore::open(directory.path(), "staging").unwrap();
    let mut input = Input {
        version: EMPTY_VERSION.into(),
        environment: None,
        enabled: true,
        store_id: Uuid::new_v4().to_string(),
        client_id: Uuid::new_v4().to_string(),
        client_secret: "test-secret".into(),
        webhook_public_key: STANDARD.encode(PUBLIC_KEY.to_public_key_der().unwrap().as_bytes()),
    };
    let reject = |_| async { Err(ApiError::new(StatusCode::BAD_GATEWAY, "Test rejection")) };
    let denied = update(&store, &input, reject).await;
    assert!(matches!(denied, Err(error) if error.status == StatusCode::BAD_GATEWAY));
    assert!(store.read().unwrap().is_none());

    let mut checks = 0;
    let active = update(&store, &input, |config| {
        checks += 1;
        assert_eq!(config.store_id, input.store_id);
        assert_eq!(config.client_secret, input.client_secret);
        assert_eq!(
            config.webhook_public_keys.as_slice(),
            std::slice::from_ref(&*PUBLIC_KEY)
        );
        assert_eq!(config.token_url, "https://id.teya.xyz/oauth/v2/oauth-token");
        std::future::ready(Ok(()))
    })
    .await
    .unwrap();
    assert_eq!(checks, 1);
    assert!(active.enabled && active.profiles["staging"].activated);
    input.version = active.version;
    input.enabled = false;
    input.client_secret.clear();
    input.webhook_public_key.clear();
    let paused = update(&store, &input, |_| async {
        panic!("Pausing new orders must work while Teya is unavailable")
    })
    .await
    .unwrap();
    assert!(!paused.enabled && paused.profiles["staging"].activated);
    assert_eq!(paused.profiles["staging"].client_secret, "test-secret");
    input.version = paused.version;
    input.enabled = true;
    assert!(update(&store, &input, reject).await.is_err());
    let persisted = store.read().unwrap().unwrap();
    assert_eq!(persisted.version, input.version);
    assert!(!persisted.enabled && persisted.profiles["staging"].activated);
    let active = update(&store, &input, |_| async { Ok(()) }).await.unwrap();
    assert!(active.enabled && active.profiles["staging"].activated);
}

#[tokio::test]
async fn switching_legacy_checkout_preserves_both_profiles_and_rechecks_oauth() {
    let directory = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let webhook_key = STANDARD.encode(PUBLIC_KEY.to_public_key_der().unwrap().as_bytes());
    // Both environments can have identical identifiers. Their secrets belong to separate profiles.
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.path().join("settings.json"))
        .unwrap();
    serde_json::to_writer(
        file,
        &serde_json::json!({
            "version": "legacy", "environment": "staging", "enabled": true, "activated": true,
            "store_id": "store", "client_id": "client", "client_secret": "staging-fixture",
            "webhook_public_key": webhook_key,
        }),
    )
    .unwrap();
    let store = AdminStore::open(directory.path(), "production").unwrap();
    let mut input = Input {
        version: "legacy".into(),
        environment: Some("production".into()),
        enabled: true,
        store_id: "store".into(),
        client_id: "client".into(),
        client_secret: String::new(),
        webhook_public_key: String::new(),
    };
    async fn unused(_: TeyaConfig) -> ApiResult<()> {
        panic!("unexpected OAuth call")
    }
    assert!(
        matches!(update(&store, &input, unused).await, Err(e) if e.status == StatusCode::BAD_REQUEST)
    );
    input.client_secret = "production-fixture".into();
    assert!(
        matches!(update(&store, &input, unused).await, Err(e) if e.status == StatusCode::BAD_REQUEST)
    );
    input.webhook_public_key = webhook_key;
    let rejected = update(&store, &input, |_| async {
        Err(ApiError::new(StatusCode::BAD_GATEWAY, "rejected"))
    })
    .await;
    assert!(rejected.is_err());
    let previous = store.read().unwrap().unwrap();
    assert_eq!(previous.environment, "staging");
    assert_eq!(previous.version, input.version);
    assert_eq!(previous.profiles.len(), 1);
    let production = update(&store, &input, |config| async move {
        assert_eq!(config.token_url, "https://id.teya.com/oauth/v2/oauth-token");
        assert_eq!(config.client_secret, "production-fixture");
        Ok(())
    })
    .await
    .unwrap();
    let gateway = production.gateway().unwrap();
    assert_eq!(gateway.configs.len(), 2);
    assert_eq!(gateway.checkout().unwrap().environment, "production");

    input.environment = Some("staging".into());
    input.version = production.version;
    input.client_secret.clear();
    input.webhook_public_key.clear();
    let staging = update(&store, &input, |config| async move {
        assert_eq!(config.token_url, "https://id.teya.xyz/oauth/v2/oauth-token");
        assert_eq!(config.client_secret, "staging-fixture");
        Ok(())
    })
    .await
    .unwrap();
    input.environment = None;
    input.version = staging.version;
    input.enabled = false;
    let reopened = AdminStore::open(directory.path(), "production").unwrap();
    let paused = update(&reopened, &input, unused).await.unwrap();
    assert_eq!(paused.environment, "staging");
    assert_eq!(
        paused.profiles["production"].client_secret,
        "production-fixture"
    );
    let gateway = paused.gateway().unwrap();
    assert_eq!(gateway.configs.len(), 2);
    assert!(gateway.checkout().is_none());
}
