use super::{TestApp, product_input};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};

const ADMIN: &str = "/api/admin/products";
const ORDER: &str = "/api/admin/products/order";

fn active_ids(rows: &Value) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut reached_archive = false;
    for product in rows.as_array().unwrap() {
        if product["active"].as_bool().unwrap() {
            assert!(
                !reached_archive,
                "active products precede archived products"
            );
            assert_eq!(product["position"], ids.len());
            ids.push(product["id"].as_i64().unwrap());
        } else {
            reached_archive = true;
            assert_eq!(product.get("position"), Some(&Value::Null));
        }
    }
    ids
}

async fn assert_order(app: &TestApp, admin: &Client, expected: &[i64]) {
    let public = app.get(&app.client(), "/api/products").await;
    assert_eq!(public.as_array().unwrap().len(), expected.len());
    assert_eq!(active_ids(&public), expected);
    assert_eq!(active_ids(&app.get(admin, ADMIN).await), expected);
}

fn change(previous: &[i64], next: &[i64]) -> Value {
    json!({"previous_ids":previous,"product_ids":next})
}

#[tokio::test]
#[ignore = "requires real PostgreSQL via TEST_DATABASE_URL"]
async fn catalog_order_is_admin_only_and_rejects_malformed_or_stale_snapshots() {
    let app = TestApp::new().await;
    let admin = app.login("admin@example.test").await;
    let customer = app.login("catalog-customer@example.test").await;
    let guest = app.client();
    let before = active_ids(&app.get(&guest, "/api/products").await);
    let mut next = before.clone();
    next.rotate_left(1);
    let valid = change(&before, &next);
    for (client, expected) in [
        (&guest, StatusCode::UNAUTHORIZED),
        (&customer, StatusCode::FORBIDDEN),
    ] {
        app.call(client, Method::PUT, ORDER, Some(&valid), expected)
            .await;
    }
    let no_csrf = admin
        .put(format!("{}{ORDER}", app.url))
        .header("x-brunch-request", "")
        .json(&valid)
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), StatusCode::FORBIDDEN);

    let mut duplicate = before.clone();
    duplicate[1] = duplicate[0];
    let mut unknown = before.clone();
    unknown[1] = i64::MAX;
    for malformed in [
        change(&before, &duplicate),
        change(&duplicate, &duplicate),
        change(&before, &before[1..]),
        change(&before, &unknown),
        change(&[0], &[0]),
        change(&[-1], &[-1]),
    ] {
        app.call(
            &admin,
            Method::PUT,
            ORDER,
            Some(&malformed),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    for malformed in [
        json!({"product_ids":next}),
        json!({"previous_ids":before,"product_ids":"bad"}),
    ] {
        let response = admin
            .put(format!("{}{ORDER}", app.url))
            .json(&malformed)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_client_error());
    }
    // Both arrays form a valid permutation, but their membership no longer matches.
    app.call(
        &admin,
        Method::PUT,
        ORDER,
        Some(&change(&unknown, &unknown)),
        StatusCode::CONFLICT,
    )
    .await;
    assert_order(&app, &admin, &before).await;

    let prices_before = app.count("product_prices").await;
    let product_before = app.get(&admin, ADMIN).await[0].clone();
    for _ in 0..2 {
        let saved = app
            .call(&admin, Method::PUT, ORDER, Some(&valid), StatusCode::OK)
            .await;
        assert_eq!(saved, json!({"product_ids":next}));
    }
    let mut stale_target = before.clone();
    stale_target.reverse();
    app.call(
        &admin,
        Method::PUT,
        ORDER,
        Some(&change(&before, &stale_target)),
        StatusCode::CONFLICT,
    )
    .await;
    assert_order(&app, &admin, &next).await;
    let product_after = app
        .get(&admin, ADMIN)
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == product_before["id"])
        .unwrap()
        .clone();
    assert_eq!(product_before["version"], product_after["version"]);
    assert_eq!(app.count("product_prices").await, prices_before);
    app.close().await;
}

#[tokio::test]
#[ignore = "requires real PostgreSQL via TEST_DATABASE_URL"]
async fn catalog_order_appends_creations_and_reactivations_and_compacts_removals() {
    let app = TestApp::new().await;
    let admin = app.login("admin@example.test").await;
    sqlx::query("UPDATE products SET active=false")
        .execute(&app.pool)
        .await
        .unwrap();
    assert_order(&app, &admin, &[]).await;
    app.call(
        &admin,
        Method::PUT,
        ORDER,
        Some(&change(&[], &[])),
        StatusCode::OK,
    )
    .await;
    let a = app
        .post(
            &admin,
            ADMIN,
            &json!({"name":"A","price_cents":100,"images":["/images/cover.jpg"]}),
        )
        .await;
    let b = app
        .post(
            &admin,
            ADMIN,
            &json!({"name":"B","price_cents":100,"active":false}),
        )
        .await;
    let c = app
        .post(
            &admin,
            ADMIN,
            &json!({"name":"C","price_cents":100,"stock":0}),
        )
        .await;
    let (a_id, b_id, c_id) = (
        a["id"].as_i64().unwrap(),
        b["id"].as_i64().unwrap(),
        c["id"].as_i64().unwrap(),
    );
    assert_eq!(a["position"], 0);
    assert_eq!(b.get("position"), Some(&Value::Null));
    assert_eq!(c["position"], 1);
    assert_order(&app, &admin, &[a_id, c_id]).await;

    let change_active = async |product: &Value, active: bool| {
        let mut input = product_input(product);
        input["active"] = json!(active);
        app.call(
            &admin,
            Method::PUT,
            &format!("{ADMIN}/{}", product["id"]),
            Some(&input),
            StatusCode::OK,
        )
        .await
    };
    let archived = change_active(&a, false).await;
    assert_eq!(archived.get("position"), Some(&Value::Null));
    assert_order(&app, &admin, &[c_id]).await;
    app.call(
        &admin,
        Method::PUT,
        ORDER,
        Some(&change(&[a_id, c_id], &[c_id, a_id])),
        StatusCode::CONFLICT,
    )
    .await;
    assert_eq!(change_active(&b, true).await["position"], 1);
    let restored = change_active(&archived, true).await;
    assert_eq!(restored["images"], a["images"]);
    assert_eq!(restored["position"], 2);
    assert_order(&app, &admin, &[c_id, b_id, a_id]).await;

    // Products referenced by orders/prices are archived. Exercise a physical
    // deletion with a fixture that has no historical references.
    let removable: i64 =
        sqlx::query_scalar("INSERT INTO products(name,price_cents) VALUES ('D',100) RETURNING id")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    let appended = [c_id, b_id, a_id, removable];
    app.call(
        &admin,
        Method::PUT,
        ORDER,
        Some(&change(&appended, &[a_id, removable, c_id, b_id])),
        StatusCode::OK,
    )
    .await;
    sqlx::query("DELETE FROM products WHERE id=$1")
        .bind(removable)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_order(&app, &admin, &[a_id, c_id, b_id]).await;
    app.close().await;
}

#[tokio::test]
#[ignore = "requires real PostgreSQL via TEST_DATABASE_URL"]
async fn catalog_order_serializes_concurrent_writers_and_preserves_product_edits() {
    let app = TestApp::new().await;
    let admin = app.login("admin@example.test").await;
    let products = app.get(&admin, ADMIN).await;
    let before = active_ids(&products);
    let mut proposed = before.clone();
    proposed.rotate_left(1);
    let mut other = before.clone();
    other.reverse();
    let put = |body: Value| admin.put(format!("{}{ORDER}", app.url)).json(&body).send();
    let (first, second) = tokio::join!(
        put(change(&before, &proposed)),
        put(change(&before, &other))
    );
    let (a, b) = (first.unwrap().status(), second.unwrap().status());
    let winner = match (a, b) {
        (StatusCode::OK, StatusCode::CONFLICT) => proposed,
        (StatusCode::CONFLICT, StatusCode::OK) => other,
        _ => panic!("Concurrent reorder responses: {a}, {b}"),
    };
    assert_order(&app, &admin, &winner).await;

    let mut edited = product_input(&products[0]);
    edited["name"] = json!("Ručně upravený název");
    let edit_path = format!("{ADMIN}/{}", products[0]["id"]);
    let mut next = winner.clone();
    next.reverse();
    let (ordered, saved) = tokio::join!(
        put(change(&winner, &next)),
        app.call(
            &admin,
            Method::PUT,
            &edit_path,
            Some(&edited),
            StatusCode::OK
        )
    );
    assert_eq!(ordered.unwrap().status(), StatusCode::OK);
    assert_eq!(saved["name"], edited["name"]);
    assert_order(&app, &admin, &next).await;

    let first_new = json!({"name":"Nové A","price_cents":100});
    let second_new = json!({"name":"Nové B","price_cents":200});
    let (a, b, reorder) = tokio::join!(
        app.post(&admin, ADMIN, &first_new),
        app.post(&admin, ADMIN, &second_new),
        put(change(&next, &winner))
    );
    let expected_prefix = match reorder.unwrap().status() {
        StatusCode::OK => winner,
        StatusCode::CONFLICT => next,
        status => panic!("Concurrent creation/reorder response: {status}"),
    };
    let actual = active_ids(&app.get(&admin, ADMIN).await);
    assert_eq!(&actual[..expected_prefix.len()], expected_prefix);
    let mut appended = actual[expected_prefix.len()..].to_vec();
    let mut created = [a["id"].as_i64().unwrap(), b["id"].as_i64().unwrap()];
    appended.sort_unstable();
    created.sort_unstable();
    assert_eq!(appended, created);
    assert_order(&app, &admin, &actual).await;
    app.close().await;
}
