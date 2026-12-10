use super::*;
use rand::{SeedableRng, rngs::StdRng};
use rsa::{
    RsaPrivateKey, RsaPublicKey,
    pkcs8::{EncodePublicKey, LineEnding},
};

#[tokio::test]
async fn activation_requires_valid_oauth_and_reactivation_after_a_pause_checks_again() {
    let directory = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let store = AdminStore::open(directory.path(), "staging").unwrap();
    let key = RsaPrivateKey::new(&mut StdRng::seed_from_u64(173), 2048).unwrap();
    let mut input = Input {
        version: EMPTY_VERSION.into(),
        enabled: true,
        store_id: Uuid::new_v4().to_string(),
        client_id: Uuid::new_v4().to_string(),
        client_secret: "test-secret".into(),
        webhook_public_key: RsaPublicKey::from(&key)
            .to_public_key_pem(LineEnding::LF)
            .unwrap(),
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
        assert_eq!(config.token_url, "https://id.teya.xyz/oauth/v2/oauth-token");
        std::future::ready(Ok(()))
    })
    .await
    .unwrap();
    assert_eq!(checks, 1);
    assert!(active.enabled && active.activated);
    input.version = active.version;
    input.enabled = false;
    input.client_secret.clear();
    input.webhook_public_key.clear();
    let paused = update(&store, &input, |_| async {
        panic!("Pausing new orders must work while Teya is unavailable")
    })
    .await
    .unwrap();
    assert!(!paused.enabled && paused.activated);
    assert_eq!(paused.client_secret, "test-secret");
    input.version = paused.version;
    input.enabled = true;
    assert!(update(&store, &input, reject).await.is_err());
    let persisted = store.read().unwrap().unwrap();
    assert_eq!(persisted.version, input.version);
    assert!(!persisted.enabled && persisted.activated);
    let active = update(&store, &input, |_| async { Ok(()) }).await.unwrap();
    assert!(active.enabled && active.activated);
}
