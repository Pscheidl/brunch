use super::{Order, OrderUpdate, persist_order_update};
use crate::{ApiError, ApiResult, AppState, auth};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get},
};
use chrono::{Datelike, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/blocked-dates", get(list).post(add))
        .route("/api/admin/blocked-dates/{date}", delete(remove))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DateRange {
    start_date: String,
    end_date: String,
}

fn parse_date(value: &str) -> ApiResult<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|date| (1..=9999).contains(&date.year()) && date.to_string() == value)
        .ok_or_else(|| ApiError::bad_request("Datum zadejte ve formátu RRRR-MM-DD."))
}

async fn days(
    conn: &mut PgConnection,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
) -> ApiResult<Json<Value>> {
    let listed: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('date',b.date,'cancelled_orders',COALESCE((
             SELECT jsonb_agg(jsonb_build_object('id',o.id,'number',o.number,'refund_required',
                        o.number NOT LIKE 'TEST-%' AND o.payment_status <> 'refunded' AND
                        (o.payment_status='paid' OR EXISTS (
                            SELECT 1 FROM payment_receipts r WHERE r.order_id=o.id
                                AND r.currency='CZK' AND r.amount_cents=o.total_cents
                        ))) ORDER BY o.number, o.id)
             FROM orders o WHERE o.cancelled_for_block=b.id
         ), '[]'::jsonb))
         FROM blocked_order_dates b
         WHERE ($1::date IS NULL OR b.date >= $1) AND ($2::date IS NULL OR b.date <= $2)
         ORDER BY b.date",
    )
    .bind(start)
    .bind(end)
    .fetch_all(conn)
    .await?;
    Ok(Json(json!({"days":listed})))
}

async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    auth::require_admin(&state, &headers).await?;
    let mut conn = state.pool.acquire().await?;
    days(&mut conn, None, None).await
}

#[derive(FromRow)]
struct BlockedOrder {
    block_id: i64,
    #[sqlx(flatten)]
    order: Order,
}

async fn add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(range): Json<DateRange>,
) -> ApiResult<Json<Value>> {
    let admin = auth::require_admin(&state, &headers).await?;
    let start = parse_date(&range.start_date)?;
    let end = parse_date(&range.end_date)?;
    if !(0..366).contains(&(end - start).num_days()) {
        return Err(ApiError::bad_request(
            "Zvolte vzestupný rozsah nejvýše 366 dní.",
        ));
    }
    let mut tx = state.pool.begin().await?;
    // Checkouts take a shared lock on this row before validating their date.
    sqlx::query("SELECT id FROM shop_settings WHERE id=1 FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if start
        < Utc::now()
            .with_timezone(&chrono_tz::Europe::Prague)
            .date_naive()
    {
        return Err(ApiError::bad_request(
            "Blokovat můžete dnešní nebo budoucí termíny.",
        ));
    }
    sqlx::query(
        "INSERT INTO order_date_blocks(date,created_by)
         SELECT $1::date + offset_days, $3 FROM generate_series(0, $2::date - $1::date) AS offset_days
         ON CONFLICT (date) WHERE removed_at IS NULL DO NOTHING",
    ).bind(start).bind(end).bind(admin.id).execute(&mut *tx).await?;
    let orders: Vec<BlockedOrder> = sqlx::query_as(
        "SELECT b.id AS block_id, o.* FROM orders o JOIN blocked_order_dates b ON b.date=o.delivery_date
         WHERE b.date BETWEEN $1 AND $2 AND o.status IN ('awaiting_payment','new','confirmed','out_for_delivery')
         ORDER BY o.id FOR UPDATE OF o",
    ).bind(start).bind(end).fetch_all(&mut *tx).await?;
    let ids: Vec<Uuid> = orders.iter().map(|record| record.order.id).collect();
    super::lock_stock_for_restoration(&mut tx, &ids).await?;
    for BlockedOrder { block_id, order } in orders {
        if order.payment_method == "card" && order.status == "awaiting_payment" {
            // With a known or in-flight session keep reconciliation alive for late receipts.
            // A signed provider notification can also recover an unknown session later.
            sqlx::query(
                "UPDATE payment_attempts SET checkout_url=NULL,
                 state=CASE WHEN state='pending' AND session_id IS NULL AND candidate_session_id IS NULL
                            AND lease_id IS NULL AND failures=0 THEN 'expired' ELSE state END WHERE order_id=$1",
            ).bind(order.id).execute(&mut *tx).await?;
        }
        let update = OrderUpdate {
            status: "cancelled".to_owned(),
            payment_status: order.payment_status.clone(),
            version: order.version,
        };
        persist_order_update(&mut tx, admin.id, &order, &update, Some(block_id)).await?;
    }
    let result = days(&mut tx, Some(start), Some(end)).await?;
    tx.commit().await?;
    Ok(result)
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(value): Path<String>,
) -> ApiResult<StatusCode> {
    let admin = auth::require_admin(&state, &headers).await?;
    let date = parse_date(&value)?;
    let mut tx = state.pool.begin().await?;
    sqlx::query("SELECT id FROM shop_settings WHERE id=1 FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE order_date_blocks SET removed_at=now(), removed_by=$2 WHERE date=$1 AND removed_at IS NULL")
        .bind(date).bind(admin.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
