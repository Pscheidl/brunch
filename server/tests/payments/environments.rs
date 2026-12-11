use super::*;
use brunch_server::{config::AppEnvironment, payments::settings::AdminStore};
use std::{fs, os::unix::fs::OpenOptionsExt};

#[tokio::test]
#[ignore = "requires real PostgreSQL via TEST_DATABASE_URL"]
async fn live_shop_restricts_sandbox_checkout_and_preserves_its_store_when_switching() {
    let directory = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.path().join("settings.json"))
        .unwrap();
    serde_json::to_writer(file, &json!({
        "version": "legacy", "environment": "staging", "enabled": true, "activated": true,
        "store_id": "test-store", "client_id": "test-client", "client_secret": "fixture-staging",
        "webhook_public_key": public_key(),
    })).unwrap();
    let mut app = TestApp::new(None).await;
    let config = Arc::make_mut(&mut app.state.config);
    config.app_env = AppEnvironment::Production;
    config.teya_admin = Some(AdminStore::open(directory.path(), "production").unwrap());
    app.restart().await;
    let customer = app.login("customer@example.test").await;
    let admin = app.login_admin().await;
    let mut order = app.order_input(&admin, "card").await;
    order["payment_environment"] = json!("staging");
    let public = app.get(&customer, "/api/settings").await;
    assert_eq!(public["online_payment_enabled"], false);
    assert!(public["online_payment_environment"].is_null());
    app.post(&customer, "/api/orders", &order, StatusCode::CONFLICT)
        .await;
    app.post(&admin, "/api/orders", &order, StatusCode::OK)
        .await;

    let path = "/api/admin/teya-settings";
    let options = app.get(&admin, path).await;
    assert_eq!(options["environment"], "staging");
    assert_eq!(options["enabled"], true);
    let mut change = json!({
        "version": options["version"], "environment": "production", "enabled": false,
        "store_id": "live-store", "client_id": "live-client", "client_secret": "fixture-production",
        "webhook_public_key": public_key(),
    });
    let put = |body: &Value| admin.put(format!("{}{path}", app.url)).json(body).send();
    let saved: Value = put(&change)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(saved["environment"], "production");
    assert_eq!(saved["enabled"], false);
    assert_eq!(saved["store_id"], "live-store");
    assert_eq!(
        saved["profiles"],
        json!({
            "staging": {"store_id":"test-store","client_id":"test-client","store_locked":true,"configured":true},
            "production": {"store_id":"live-store","client_id":"live-client","store_locked":false,"configured":true},
        })
    );
    let response = saved.to_string();
    for private in [
        "fixture-production",
        "fixture-staging",
        "client_secret",
        "webhook_public_key",
        "BEGIN PUBLIC KEY",
    ] {
        assert!(!response.contains(private));
    }
    assert_eq!(
        app.get(&admin, "/api/settings").await["online_payment_enabled"],
        false
    );
    change["version"] = saved["version"].clone();
    change["environment"] = json!("staging");
    change["store_id"] = json!("another-test-store");
    assert_eq!(put(&change).await.unwrap().status(), StatusCode::CONFLICT);
    assert_eq!(app.get(&admin, path).await, saved);
    app.close().await;
}
