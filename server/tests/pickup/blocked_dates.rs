use super::*;
use chrono::{Days, NaiveDate};

const BLOCKS: &str = "/api/admin/blocked-dates";

fn range(first: NaiveDate, last: NaiveDate) -> Value {
    json!({ "start_date": first, "end_date": last })
}

async fn reopen(app: &TestApp, admin: &Client, date: NaiveDate) {
    let response = admin
        .delete(format!("{}{BLOCKS}/{date}", app.url))
        .header("Content-Type", "application/json")
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn blocks_cancel_active_orders_once_and_reopen_only_the_selected_day() {
    let app = TestApp::new().await;
    let admin = app.login("admin@example.test").await;
    let guest = app.client();
    let customer = app.login("customer@example.test").await;
    let pickup = enable(&app, &admin).await;
    let delivery = app.order_input(&guest, "buyer@example.test", None).await;
    let pickup = pickup_input(&app, &guest, &pickup["version"]).await;
    let options = app.get(&guest, "/api/delivery-options").await;
    let date = |i: usize| {
        options["dates"][i]["value"]
            .as_str()
            .unwrap()
            .parse::<NaiveDate>()
            .unwrap()
    };
    let (first, last, unaffected) = (date(0), date(1), date(2));
    let block = range(first, last);
    for (client, status) in [
        (&guest, StatusCode::UNAUTHORIZED),
        (&customer, StatusCode::FORBIDDEN),
    ] {
        app.call(client, Method::GET, BLOCKS, None, status).await;
        app.call(client, Method::POST, BLOCKS, Some(&block), status)
            .await;
        app.call(
            client,
            Method::DELETE,
            &format!("{BLOCKS}/{first}"),
            Some(&json!({})),
            status,
        )
        .await;
    }
    for invalid in [
        range(last, first),
        range(first, first + Days::new(366)),
        range(NaiveDate::from_ymd_opt(2020, 1, 1).unwrap(), first),
    ] {
        app.call(
            &admin,
            Method::POST,
            BLOCKS,
            Some(&invalid),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    let product = delivery["items"][0]["product_id"].as_i64().unwrap();
    sqlx::query("UPDATE products SET stock=12 WHERE id=$1")
        .bind(product)
        .execute(&app.pool)
        .await
        .unwrap();
    let delivered = app.post(&guest, "/api/orders", &delivery).await;
    let id = Uuid::parse_str(delivered["id"].as_str().unwrap()).unwrap();
    // A completed delivery on the same calendar day is part of order history.
    sqlx::query("UPDATE orders SET status='delivered',payment_status='paid' WHERE id=$1")
        .bind(id)
        .execute(&app.pool)
        .await
        .unwrap();
    let mut active = Vec::new();
    for (mut request, day) in [
        (delivery.clone(), first),
        (pickup.clone(), last),
        (delivery.clone(), unaffected),
    ] {
        request["idempotency_key"] = json!(Uuid::new_v4());
        request["delivery_date"] = json!(day);
        let order = app.post(&guest, "/api/orders", &request).await;
        active.push((request, order));
    }
    let result = app.post(&admin, BLOCKS, &block).await;
    let days = result["days"].as_array().unwrap();
    assert_eq!(days.len() as i64, (last - first).num_days() + 1);
    let options = app.get(&guest, "/api/delivery-options").await;
    assert_eq!(options["dates"][0]["value"], json!(unaffected));
    assert_eq!(
        options["blocked_dates"].as_array().unwrap().len(),
        days.len()
    );
    assert_eq!(options["blocked_dates"][0], json!(first));
    for (idx, day) in [(0, first), (1, last)] {
        let cancelled =
            days.iter().find(|row| row["date"] == json!(day)).unwrap()["cancelled_orders"]
                .as_array()
                .unwrap();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0]["id"], active[idx].1["id"]);
        assert_eq!(cancelled[0]["number"], active[idx].1["number"]);
        assert_eq!(
            app.post(&guest, "/api/orders", &active[idx].0).await["status"],
            "cancelled"
        );
    }
    assert_eq!(
        app.post(&guest, "/api/orders", &delivery).await["status"],
        "delivered"
    );
    assert_eq!(
        app.post(&guest, "/api/orders", &active[2].0).await["status"],
        "new"
    );
    let stock: i32 = sqlx::query_scalar("SELECT stock FROM products WHERE id=$1")
        .bind(product)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stock, 10);
    let mails: i64 =
        sqlx::query_scalar("SELECT count(*) FROM outbox WHERE subject LIKE '%Zrušen%'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(mails, 2);
    let after_cancel = counts(&app).await;
    app.post(&admin, BLOCKS, &block).await;
    app.post(&admin, BLOCKS, &range(last, last)).await;
    assert_eq!(app.get(&admin, BLOCKS).await, result);
    for (template, _) in &active[..2] {
        let mut forged = template.clone();
        forged["idempotency_key"] = json!(Uuid::new_v4());
        app.call(
            &guest,
            Method::POST,
            "/api/orders",
            Some(&forged),
            StatusCode::CONFLICT,
        )
        .await;
    }
    assert_eq!(counts(&app).await, after_cancel);
    reopen(&app, &admin, first).await;
    reopen(&app, &admin, first).await;
    let now = app.get(&guest, "/api/delivery-options").await;
    assert_eq!(now["dates"][0]["value"], json!(first));
    assert!(
        now["blocked_dates"]
            .as_array()
            .unwrap()
            .contains(&json!(last))
    );
    assert_eq!(
        app.post(&guest, "/api/orders", &active[0].0).await["status"],
        "cancelled"
    );
    let mut replacement = active[0].0.clone();
    replacement["idempotency_key"] = json!(Uuid::new_v4());
    assert_eq!(
        app.post(&guest, "/api/orders", &replacement).await["status"],
        "new"
    );
    app.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn blocking_serializes_with_an_in_flight_checkout() {
    let app = TestApp::new().await;
    let guest = app.client();
    let admin = app.login("admin@example.test").await;
    let order = app.order_input(&guest, "race@example.test", None).await;
    let date = order["delivery_date"].as_str().unwrap().parse().unwrap();
    let mut hold = app.pool.begin().await.unwrap();
    let blocker = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *hold)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM products WHERE id=$1 FOR UPDATE")
        .bind(order["items"][0]["product_id"].as_i64().unwrap())
        .fetch_one(&mut *hold)
        .await
        .unwrap();
    let pending = guest.post(format!("{}/api/orders", app.url)).json(&order);
    let checkout = tokio::spawn(async move { pending.send().await.unwrap() });
    app.wait_for_blocked_request(blocker).await;
    let pending = admin
        .post(format!("{}{BLOCKS}", app.url))
        .json(&range(date, date));
    let block = tokio::spawn(async move { pending.send().await.unwrap() });
    hold.commit().await.unwrap();
    let (accepted, blocked) = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        (checkout.await.unwrap(), block.await.unwrap())
    })
    .await
    .unwrap();
    assert_eq!(accepted.status(), StatusCode::OK);
    assert!(blocked.status().is_success());
    let result: Value = blocked.json().await.unwrap();
    assert_eq!(
        result["days"][0]["cancelled_orders"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        app.post(&guest, "/api/orders", &order).await["status"],
        "cancelled"
    );
    app.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn failure_on_second_cancellation_rolls_back_the_whole_range() {
    let app = TestApp::new().await;
    let admin = app.login("admin@example.test").await;
    let guest = app.client();
    let mut input = app.order_input(&guest, "rollback@example.test", None).await;
    let day: NaiveDate = input["delivery_date"].as_str().unwrap().parse().unwrap();
    let other: NaiveDate = app.get(&guest, "/api/delivery-options").await["dates"][1]["value"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    app.post(&guest, "/api/orders", &input).await;
    input["idempotency_key"] = json!(Uuid::new_v4());
    input["delivery_date"] = json!(other);
    app.post(&guest, "/api/orders", &input).await;
    let before = counts(&app).await;
    sqlx::raw_sql(
        "CREATE FUNCTION fail_second_cancellation() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           IF NEW.status='cancelled' AND (SELECT count(*) FROM order_history WHERE status='cancelled')>0 THEN
             RAISE EXCEPTION 'Injected failure on second cancellation';
           END IF;
           RETURN NEW;
         END $$;
         CREATE TRIGGER reject_second BEFORE INSERT ON order_history FOR EACH ROW EXECUTE FUNCTION fail_second_cancellation()"
    ).execute(&app.pool).await.unwrap();
    let block = range(day, other);
    app.call(
        &admin,
        Method::POST,
        BLOCKS,
        Some(&block),
        StatusCode::INTERNAL_SERVER_ERROR,
    )
    .await;
    assert_eq!(counts(&app).await, before);
    assert_eq!(app.get(&admin, BLOCKS).await["days"], json!([]));
    let cancelled: i64 = sqlx::query_scalar("SELECT count(*) FROM orders WHERE status='cancelled'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(cancelled, 0);
    app.close().await;
}
