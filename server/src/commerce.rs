mod blocked_dates;
mod categories;
mod customer;
mod pickup;
mod team_orders;

mod invoices;
mod site_settings;
mod terms;

use crate::{ApiError, ApiResult, AppState, auth, client_ip, mail};
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, Utc};
#[path = "../../src/working_day.rs"]
mod calendar;
use calendar::{first_order_date, working_day};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

const MAX_PRICE: i64 = 10_000_000;
const MAX_TOTAL: i64 = 1_000_000_000;
const MAX_STOCK: i32 = 1_000_000;
const STATUSES: [&str; 7] = [
    "awaiting_payment",
    "new",
    "confirmed",
    "out_for_delivery",
    "delivered",
    "cancelled",
    "expired",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .merge(blocked_dates::routes())
        .merge(invoices::routes())
        .merge(customer::routes())
        .merge(pickup::routes())
        .merge(team_orders::routes())
        .merge(categories::routes())
        .merge(site_settings::routes())
        .merge(terms::routes())
        .route("/api/products", get(products))
        .route("/api/settings", get(settings))
        .route("/api/delivery-options", get(delivery_options))
        .route("/api/orders", post(create_order))
        .route("/api/orders/mine", get(my_orders))
        .route(
            "/api/admin/products",
            get(admin_products).post(create_product),
        )
        .route(
            "/api/admin/products/order",
            put(reorder_products).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .route("/api/admin/products/{id}", put(update_product))
        .route("/api/admin/products/{id}/prices", get(price_history))
        .route("/api/admin/orders", get(admin_orders))
        .route("/api/admin/orders/bulk-status", post(bulk_order_status))
        .route(
            "/api/admin/orders/{id}",
            get(admin_order).patch(update_order),
        )
        .route("/api/admin/orders/{id}/refund", post(record_refund))
        .route(
            "/api/admin/settings",
            get(admin_settings).put(update_settings),
        )
        .route(
            "/api/admin/delivery-areas",
            get(admin_delivery_areas).post(create_delivery_area),
        )
        .route("/api/admin/delivery-areas/{id}", put(update_delivery_area))
        .route("/api/admin/customers", get(customers))
}

#[derive(Clone, Serialize, FromRow)]
struct Product {
    id: i64,
    name: String,
    description: String,
    craft_note: String,
    category: String,
    tag: String,
    weight: String,
    price_cents: i64,
    ingredients: String,
    allergens: String,
    image: String,
    images: Vec<String>,
    active: bool,
    #[sqlx(default)]
    position: Option<i64>,
    stock: Option<i32>,
    minimum_quantity: i32,
    banquet: bool,
    variants: Vec<String>,
    version: i64,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProductInput {
    name: String,
    #[serde(default)]
    description: String,
    craft_note: Option<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    weight: String,
    price_cents: i64,
    #[serde(default)]
    ingredients: String,
    #[serde(default)]
    allergens: String,
    image: Option<String>,
    images: Option<Vec<String>>,
    #[serde(default = "default_true")]
    active: bool,
    // Product editors may echo the read-only position from the catalog response.
    #[serde(rename = "position")]
    _position: Option<i64>,
    stock: Option<i32>,
    minimum_quantity: Option<i32>,
    banquet: Option<bool>,
    #[serde(default)]
    variants: Option<Vec<String>>,
    version: Option<i64>,
}

fn clean(value: &str, field: &str, max: usize, required: bool) -> ApiResult<String> {
    let value = value.trim();
    if (required && value.is_empty())
        || value.chars().count() > max
        || value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ApiError::bad_request(format!("Neplatné pole: {field}.")));
    }
    Ok(value.to_owned())
}

fn email(value: &str) -> ApiResult<String> {
    auth::normalize_email(value)
}

fn product_image_path(value: &str, required: bool) -> ApiResult<String> {
    let path = clean(value, "obrázek", 500, required)?;
    if path.starts_with("//")
        || path.contains([':', '\\', '<', '>', '"', '\''])
        || path.chars().any(char::is_whitespace)
        || path.split('/').any(|s| s == "..")
    {
        return Err(ApiError::bad_request(
            "Obrázek musí být místní URL cesta bez nadřazených složek.",
        ));
    }
    Ok(path)
}

impl ProductInput {
    fn validate(&mut self) -> ApiResult<()> {
        if let Some(variants) = &mut self.variants {
            if variants.len() > 30 {
                return Err(ApiError::bad_request("Nejvýše 30 variant produktu."));
            }
            let mut seen = HashSet::new();
            for value in variants.iter_mut() {
                *value = clean(value, "varianta", 120, true)?;
                if !seen.insert(value.clone()) {
                    return Err(ApiError::bad_request("Varianty se nesmějí opakovat."));
                }
            }
        }
        self.name = clean(&self.name, "název", 200, true)?;
        self.description = clean(&self.description, "popis", 5000, false)?;
        if let Some(note) = &mut self.craft_note {
            *note = clean(note, "poznámka z pekárny", 120, false)?;
            if note.contains(['\n', '\t', '\u{2028}', '\u{2029}']) {
                return Err(ApiError::bad_request(
                    "Poznámka z pekárny musí být na jednom řádku.",
                ));
            }
        }
        self.category = clean(&self.category, "kategorie", 80, false)?;
        self.tag = clean(&self.tag, "štítek", 80, false)?;
        self.weight = clean(&self.weight, "hmotnost", 80, false)?;
        self.ingredients = clean(&self.ingredients, "složení", 5000, false)?;
        self.allergens = clean(&self.allergens, "alergeny", 1000, false)?;
        if let Some(images) = &mut self.images {
            let mut seen = HashSet::new();
            for image in images {
                *image = product_image_path(image, true)?;
                if !seen.insert(image.as_str()) {
                    return Err(ApiError::bad_request(
                        "Fotografie produktu se nesmějí opakovat.",
                    ));
                }
            }
            // An ordered gallery also specifies the cover for single-photo readers.
            self.image = None;
        } else if let Some(image) = &mut self.image {
            *image = product_image_path(image, false)?;
        }
        if !(0..=MAX_PRICE).contains(&self.price_cents)
            || self.stock.is_some_and(|s| !(0..=MAX_STOCK).contains(&s))
        {
            return Err(ApiError::bad_request(
                "Cena nebo skladové množství jsou mimo povolený rozsah.",
            ));
        }
        Ok(())
    }
}

fn validate_banquet_product(banquet: bool, minimum_quantity: i32) -> ApiResult<()> {
    if banquet && minimum_quantity < 1 {
        return Err(ApiError::bad_request(
            "U banketního pečiva vyplňte minimální odběr alespoň 1 kus.",
        ));
    }
    if !banquet && !(0..=99).contains(&minimum_quantity) {
        return Err(ApiError::bad_request(
            "Minimální odběr běžného zboží musí být od 0 do 99 kusů.",
        ));
    }
    Ok(())
}

fn validate_banquet_quantity(quantity: i64, minimum: i32) -> ApiResult<()> {
    if quantity > 0 && quantity < i64::from(minimum) {
        return Err(ApiError::conflict(format!(
            "Minimální odběr banketního pečiva je celkem {minimum} ks. V košíku máte {quantity} ks, doplňte ještě {} ks banketního pečiva. Různé druhy můžete kombinovat.",
            i64::from(minimum) - quantity
        )));
    }
    Ok(())
}

async fn products(State(state): State<AppState>) -> ApiResult<Json<Vec<Product>>> {
    Ok(Json(
        sqlx::query_as("SELECT * FROM catalog_products WHERE active ORDER BY position")
            .fetch_all(&state.pool)
            .await?,
    ))
}

async fn admin_products(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<Product>>> {
    auth::require_admin(&state, &headers).await?;
    Ok(Json(
        sqlx::query_as("SELECT * FROM catalog_products ORDER BY position NULLS LAST, id")
            .fetch_all(&state.pool)
            .await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogOrderInput {
    previous_ids: Vec<i64>,
    product_ids: Vec<i64>,
}

async fn reorder_products(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CatalogOrderInput>,
) -> ApiResult<Json<Value>> {
    auth::require_admin(&state, &headers).await?;
    let mut remaining: HashSet<_> = input.previous_ids.iter().copied().collect();
    if input.product_ids.len() != input.previous_ids.len()
        || remaining.len() != input.previous_ids.len()
        || input
            .product_ids
            .iter()
            .any(|id| *id <= 0 || !remaining.remove(id))
    {
        return Err(ApiError::bad_request(
            "Pořadí musí obsahovat stejné produkty, každý právě jednou.",
        ));
    }

    // Reorders and membership changes write the same row. A retry is safe
    // when the first request committed but its response did not arrive.
    let result = sqlx::query(
        "UPDATE catalog_order SET product_ids=$2
         WHERE id=1 AND (product_ids=$1 OR product_ids=$2)",
    )
    .bind(input.previous_ids)
    .bind(&input.product_ids)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "Nabídka se mezitím změnila. Načtěte aktuální pořadí produktů.",
        ));
    }
    Ok(Json(json!({"product_ids": input.product_ids})))
}

async fn catalog_product(conn: &mut PgConnection, id: i64) -> ApiResult<Product> {
    Ok(sqlx::query_as("SELECT * FROM catalog_products WHERE id=$1")
        .bind(id)
        .fetch_one(conn)
        .await?)
}

async fn create_product(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut input): Json<ProductInput>,
) -> ApiResult<Json<Product>> {
    let admin = auth::require_admin(&state, &headers).await?;
    input.validate()?;
    validate_banquet_product(
        input.banquet.unwrap_or(false),
        input.minimum_quantity.unwrap_or(0),
    )?;
    let mut tx = state.pool.begin().await?;
    categories::ensure(&mut tx, &input.category).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO products(name,description,category,tag,weight,price_cents,ingredients,allergens,
                              image,active,stock,minimum_quantity,variants,banquet,images,craft_note)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) RETURNING id",
    ).bind(&input.name).bind(&input.description).bind(&input.category).bind(&input.tag)
        .bind(&input.weight).bind(input.price_cents).bind(&input.ingredients)
        .bind(&input.allergens).bind(input.image.as_deref().unwrap_or_default())
        .bind(input.active).bind(input.stock).bind(input.minimum_quantity.unwrap_or(0))
        .bind(input.variants.as_deref().unwrap_or(&[])).bind(input.banquet.unwrap_or(false))
        .bind(input.images.as_deref().unwrap_or_default())
        .bind(input.craft_note.as_deref().unwrap_or_default()).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO product_prices(product_id,price_cents,changed_by) VALUES ($1,$2,$3)")
        .bind(id)
        .bind(input.price_cents)
        .bind(admin.id)
        .execute(&mut *tx)
        .await?;
    let product = catalog_product(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(product))
}

async fn update_product(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(mut input): Json<ProductInput>,
) -> ApiResult<Json<Product>> {
    let admin = auth::require_admin(&state, &headers).await?;
    input.validate()?;
    let version = input
        .version
        .filter(|v| *v > 0)
        .ok_or_else(|| ApiError::bad_request("Chybí verze produktu."))?;
    let mut tx = state.pool.begin().await?;
    categories::ensure(&mut tx, &input.category).await?;
    let old: Product = sqlx::query_as("SELECT * FROM products WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("Produkt neexistuje."))?;
    if old.version != version {
        return Err(ApiError::conflict(
            "Produkt se mezitím změnil. Načtěte aktuální údaje.",
        ));
    }
    validate_banquet_product(
        input.banquet.unwrap_or(old.banquet),
        input.minimum_quantity.unwrap_or(old.minimum_quantity),
    )?;
    sqlx::query(
        "UPDATE products SET name=$2,description=$3,category=$4,tag=$5,weight=$6,price_cents=$7,
                 ingredients=$8,allergens=$9,image=COALESCE($10,image),active=$11,stock=$12,
                 minimum_quantity=COALESCE($13,minimum_quantity),variants=COALESCE($14,variants),
                 banquet=COALESCE($15,banquet),images=COALESCE($16,images),
                 craft_note=COALESCE($17,craft_note),version=version+1,updated_at=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(&input.name)
    .bind(&input.description)
    .bind(&input.category)
    .bind(&input.tag)
    .bind(&input.weight)
    .bind(input.price_cents)
    .bind(&input.ingredients)
    .bind(&input.allergens)
    .bind(&input.image)
    .bind(input.active)
    .bind(input.stock)
    .bind(input.minimum_quantity)
    .bind(input.variants)
    .bind(input.banquet)
    .bind(input.images)
    .bind(input.craft_note)
    .execute(&mut *tx)
    .await?;
    if old.price_cents != input.price_cents {
        sqlx::query(
            "INSERT INTO product_prices(product_id,price_cents,changed_by) VALUES ($1,$2,$3)",
        )
        .bind(id)
        .bind(input.price_cents)
        .bind(admin.id)
        .execute(&mut *tx)
        .await?;
    }
    let product = catalog_product(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(product))
}

#[derive(Serialize, FromRow)]
struct PriceEntry {
    id: i64,
    price_cents: i64,
    created_at: DateTime<Utc>,
    changed_by: Option<Uuid>,
}

async fn price_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<PriceEntry>>> {
    auth::require_admin(&state, &headers).await?;
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM products WHERE id=$1)")
        .bind(id)
        .fetch_one(&state.pool)
        .await?
    {
        return Err(ApiError::not_found("Produkt neexistuje."));
    }
    Ok(Json(sqlx::query_as("SELECT id,price_cents,created_at,changed_by FROM product_prices WHERE product_id=$1 ORDER BY id DESC")
        .bind(id).fetch_all(&state.pool).await?))
}

#[derive(Serialize, Deserialize, FromRow)]
#[serde(deny_unknown_fields)]
struct Settings {
    delivery_fee_cents: i64,
    free_delivery_from_cents: Option<i64>,
    order_email: String,
    additional_order_emails: Option<Vec<String>>,
    delivery_slots: Option<Vec<String>>,
    order_lead_days: Option<i32>,
    order_cutoff_time: Option<String>,
    banquet_minimum_quantity: Option<i32>,
    card_on_delivery_enabled: Option<bool>,
    cash_on_delivery_enabled: Option<bool>,
    version: i64,
}

struct OrderWindow {
    lead_days: u16,
    cutoff: NaiveTime,
}

impl OrderWindow {
    fn parse(lead_days: i32, cutoff: &str) -> ApiResult<Self> {
        if !(1..=365).contains(&lead_days) {
            return Err(ApiError::bad_request(
                "Předstih objednávek musí být 1 až 365 kalendářních dní.",
            ));
        }
        let cutoff = NaiveTime::parse_from_str(cutoff, "%H:%M")
            .ok()
            .filter(|_| valid_clock(cutoff))
            .ok_or_else(|| ApiError::bad_request("Zadejte čas uzávěrky ve formátu HH:MM."))?;
        Ok(Self {
            lead_days: lead_days as u16,
            cutoff,
        })
    }

    fn earliest(&self, now: DateTime<Utc>) -> Option<NaiveDate> {
        first_order_date(now, self.lead_days, self.cutoff)
    }
}

impl Settings {
    fn order_window(&self) -> ApiResult<OrderWindow> {
        OrderWindow::parse(
            self.order_lead_days.unwrap_or(1),
            self.order_cutoff_time.as_deref().unwrap_or("20:00"),
        )
    }
}

#[derive(FromRow)]
struct PublicCheckoutSettings {
    delivery_fee_cents: i64,
    free_delivery_from_cents: Option<i64>,
    delivery_postal_codes: Vec<String>,
    banquet_minimum_quantity: i32,
    card_on_delivery_enabled: bool,
    cash_on_delivery_enabled: bool,
}

async fn settings(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let mut environment = crate::payments::settings::checkout_environment(&state.config);
    if state.config.app_env == crate::config::AppEnvironment::Production
        && environment.as_deref() == Some("staging")
        && !auth::current_user(&state, &headers)
            .await?
            .is_some_and(|user| user.is_admin)
    {
        environment = None;
    }
    let checkout: PublicCheckoutSettings = sqlx::query_as(
        "SELECT delivery_fee_cents,free_delivery_from_cents,banquet_minimum_quantity,
                card_on_delivery_enabled,cash_on_delivery_enabled,
                ARRAY(SELECT postal_code FROM delivery_areas WHERE active ORDER BY postal_code) AS delivery_postal_codes
         FROM shop_settings WHERE id=1",
    ).fetch_one(&state.pool).await?;
    let site = site_settings::read(&state.pool).await?;
    let pickup = pickup::read(&state.pool).await?;
    Ok(Json(json!({
        "delivery_fee_cents": checkout.delivery_fee_cents, "free_delivery_from_cents": checkout.free_delivery_from_cents,
        "delivery_postal_codes": checkout.delivery_postal_codes, "banquet_minimum_quantity": checkout.banquet_minimum_quantity,
        "card_on_delivery_enabled": checkout.card_on_delivery_enabled, "cash_on_delivery_enabled": checkout.cash_on_delivery_enabled,
        "online_payment_enabled": environment.is_some(), "online_payment_environment": environment,
        "hero_image": site.hero_image, "hero_image_alt": site.hero_image_alt,
        "hero_eyebrow": site.hero_eyebrow, "hero_title": site.hero_title, "hero_text": site.hero_text,
        "bakery_title": site.bakery_title, "bakery_text": site.bakery_text,
        "public_contact_email": site.public_contact_email,
        "public_contact_phone": site.public_contact_phone, "seller_name": site.seller_name, "seller_address": site.seller_address,
        "seller_ico": site.seller_ico, "delivery_area_label": site.delivery_area_label, "pickup": pickup,
        "google_analytics_measurement_id": site.google_analytics_measurement_id
    })))
}

fn normalize_postal_code(value: &str) -> ApiResult<String> {
    let postal_code: String = value
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '\u{feff}')
        .collect();
    if postal_code.len() != 5
        || !postal_code
            .bytes()
            .all(|character| character.is_ascii_digit())
    {
        return Err(ApiError::bad_request("PSČ musí obsahovat pět číslic."));
    }
    Ok(postal_code)
}

#[derive(Serialize, FromRow)]
struct DeliveryArea {
    delivery_slots: Option<Vec<String>>,
    id: i64,
    postal_code: String,
    label: String,
    active: bool,
    version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryAreaInput {
    // Omitted by older clients, null to inherit, or the replacement schedule.
    #[serde(default, deserialize_with = "provided_slots")]
    delivery_slots: Option<Option<Vec<String>>>,
    postal_code: String,
    #[serde(default)]
    label: String,
    #[serde(default = "default_true")]
    active: bool,
    version: Option<i64>,
}

fn provided_slots<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<Vec<String>>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

fn valid_clock(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 5
        && bytes[2] == b':'
        && [0, 1, 3, 4].iter().all(|&i| bytes[i].is_ascii_digit())
        && &value[..2] < "24"
        && &value[3..] < "60"
}

fn normalize_slots(slots: &mut [String]) -> ApiResult<()> {
    if slots.is_empty() {
        return Err(ApiError::bad_request(
            "Zadejte alespoň jedno rozvozové okno.",
        ));
    }
    slots.sort_unstable_by(|a, b| a.trim_start().cmp(b.trim_start()));
    let mut previous_end = String::new();
    for slot in slots.iter_mut() {
        let (start, end) = slot
            .split_once(['–', '-'])
            .map(|(s, e)| (s.trim(), e.trim()))
            .filter(|(s, e)| valid_clock(s) && (valid_clock(e) || *e == "24:00") && s < e)
            .ok_or_else(|| {
                ApiError::bad_request(
                    "Rozvozové okno zadejte například jako 07:00–09:00. Konec musí být po začátku.",
                )
            })?;
        if start < previous_end.as_str() {
            return Err(ApiError::bad_request(
                "Rozvozová okna se nesmějí překrývat.",
            ));
        }
        previous_end.clear();
        previous_end.push_str(end);
        *slot = format!("{start}–{end}");
    }
    Ok(())
}

impl DeliveryAreaInput {
    fn normalize(&mut self) -> ApiResult<()> {
        self.postal_code = normalize_postal_code(&self.postal_code)?;
        self.label = clean(&self.label, "popis oblasti rozvozu", 100, false)?;
        if let Some(Some(slots)) = &mut self.delivery_slots {
            normalize_slots(slots)?;
        }
        Ok(())
    }
}

fn delivery_area_error(error: sqlx::Error) -> ApiError {
    if matches!(&error, sqlx::Error::Database(database) if database.is_unique_violation()) {
        ApiError::conflict("Toto PSČ už je v oblastech rozvozu uvedeno. Upravte existující záznam.")
    } else {
        error.into()
    }
}

async fn admin_delivery_areas(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<DeliveryArea>>> {
    auth::require_admin(&state, &headers).await?;
    Ok(Json(sqlx::query_as("SELECT id,postal_code,label,active,version,delivery_slots FROM delivery_areas ORDER BY postal_code,id")
        .fetch_all(&state.pool).await?))
}

async fn create_delivery_area(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut input): Json<DeliveryAreaInput>,
) -> ApiResult<Json<DeliveryArea>> {
    auth::require_admin(&state, &headers).await?;
    input.normalize()?;
    let mut tx = state.pool.begin().await?;
    // All coverage changes serialize with checkout's shared settings lock.
    sqlx::query("SELECT id FROM shop_settings WHERE id=1 FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    let area = sqlx::query_as("INSERT INTO delivery_areas(postal_code,label,active,delivery_slots) VALUES ($1,$2,$3,$4) RETURNING id,postal_code,label,active,version,delivery_slots")
        .bind(input.postal_code).bind(input.label).bind(input.active).bind(input.delivery_slots.flatten())
        .fetch_one(&mut *tx).await.map_err(delivery_area_error)?;
    tx.commit().await?;
    Ok(Json(area))
}

async fn update_delivery_area(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(mut input): Json<DeliveryAreaInput>,
) -> ApiResult<Json<DeliveryArea>> {
    auth::require_admin(&state, &headers).await?;
    input.normalize()?;
    let version = input
        .version
        .filter(|version| *version > 0)
        .ok_or_else(|| ApiError::bad_request("Chybí platná verze oblasti rozvozu."))?;
    let mut tx = state.pool.begin().await?;
    sqlx::query("SELECT id FROM shop_settings WHERE id=1 FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    let old: DeliveryArea = sqlx::query_as(
        "SELECT id,postal_code,label,active,version,delivery_slots FROM delivery_areas WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Oblast rozvozu neexistuje."))?;
    if old.version != version {
        return Err(ApiError::conflict(
            "Oblast rozvozu se mezitím změnila. Načtěte aktuální údaje.",
        ));
    }
    let area = sqlx::query_as("UPDATE delivery_areas SET postal_code=$2,label=$3,active=$4,delivery_slots=$5,version=version+1 WHERE id=$1 RETURNING id,postal_code,label,active,version,delivery_slots")
        .bind(id).bind(input.postal_code).bind(input.label).bind(input.active).bind(input.delivery_slots.unwrap_or(old.delivery_slots))
        .fetch_one(&mut *tx).await.map_err(delivery_area_error)?;
    tx.commit().await?;
    Ok(Json(area))
}

async fn admin_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Settings>> {
    auth::require_admin(&state, &headers).await?;
    Ok(Json(
        sqlx::query_as("SELECT * FROM shop_settings WHERE id=1")
            .fetch_one(&state.pool)
            .await?,
    ))
}

async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut input): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    auth::require_admin(&state, &headers).await?;
    input.order_email = email(&input.order_email)?;
    input.order_window()?;
    if let Some(slots) = &mut input.delivery_slots {
        normalize_slots(slots)?;
    }
    if input
        .banquet_minimum_quantity
        .is_some_and(|n| !(1..=4950).contains(&n))
    {
        return Err(ApiError::bad_request(
            "Celkový minimální odběr banketního pečiva musí být od 1 do 4950 kusů.",
        ));
    }
    if !(0..=MAX_PRICE).contains(&input.delivery_fee_cents)
        || input
            .free_delivery_from_cents
            .is_some_and(|v| !(0..=MAX_TOTAL).contains(&v))
        || input.version < 1
    {
        return Err(ApiError::bad_request(
            "Neplatné nastavení dopravy nebo verze.",
        ));
    }
    let mut tx = state.pool.begin().await?;
    let (version, additional): (i64, Vec<String>) = sqlx::query_as(
        "SELECT version,additional_order_emails FROM shop_settings WHERE id=1 FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await?;
    if input.version != version {
        return Err(ApiError::conflict(
            "Nastavení se mezitím změnilo. Načtěte aktuální údaje.",
        ));
    }
    let recipients = mail::normalize_order_recipients(
        &input.order_email,
        input
            .additional_order_emails
            .as_deref()
            .unwrap_or(&additional),
    )?;
    if input.additional_order_emails.is_some() {
        input.additional_order_emails = Some(recipients.into_iter().skip(1).collect());
    }
    let updated = sqlx::query_as(
        "UPDATE shop_settings SET delivery_fee_cents=$1, free_delivery_from_cents=$2, order_email=$3,
             delivery_slots=COALESCE($5, delivery_slots),
             additional_order_emails=COALESCE($6, additional_order_emails),
             banquet_minimum_quantity=COALESCE($7, banquet_minimum_quantity),
             card_on_delivery_enabled=COALESCE($8, card_on_delivery_enabled),
             cash_on_delivery_enabled=COALESCE($9, cash_on_delivery_enabled),
             order_lead_days=COALESCE($10, order_lead_days),
             order_cutoff_time=COALESCE($11, order_cutoff_time),
             version=version+1, updated_at=now()
         WHERE id=1 AND version=$4 RETURNING *",
    )
    .bind(input.delivery_fee_cents)
    .bind(input.free_delivery_from_cents)
    .bind(input.order_email)
    .bind(input.version)
    .bind(input.delivery_slots)
    .bind(input.additional_order_emails)
    .bind(input.banquet_minimum_quantity)
    .bind(input.card_on_delivery_enabled)
    .bind(input.cash_on_delivery_enabled)
    .bind(input.order_lead_days)
    .bind(input.order_cutoff_time)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::conflict("Nastavení se mezitím změnilo. Načtěte aktuální údaje."))?;
    tx.commit().await?;
    Ok(Json(updated))
}

async fn delivery_options(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    #[derive(FromRow)]
    struct Options {
        delivery_slots: Vec<String>,
        postal_slots: Value,
        order_lead_days: i32,
        order_cutoff_time: String,
        blocked_dates: Vec<NaiveDate>,
    }

    let now = Utc::now();
    let today = now.with_timezone(&chrono_tz::Europe::Prague).date_naive();
    let options: Options = sqlx::query_as(
        "SELECT delivery_slots, order_lead_days, order_cutoff_time,
                COALESCE((SELECT jsonb_object_agg(postal_code,delivery_slots) FROM delivery_areas
                          WHERE active AND delivery_slots IS NOT NULL), '{}'::jsonb) AS postal_slots,
                ARRAY(SELECT date FROM blocked_order_dates WHERE date >= $1 ORDER BY date) AS blocked_dates
         FROM shop_settings WHERE id=1",
    )
    .bind(today)
    .fetch_one(&state.pool)
    .await?;
    let first =
        OrderWindow::parse(options.order_lead_days, &options.order_cutoff_time)?.earliest(now);
    let labels = [
        "Pondělí",
        "Úterý",
        "Středa",
        "Čtvrtek",
        "Pátek",
        "Sobota",
        "Neděle",
    ];
    let dates: Vec<_> = first
        .into_iter()
        .flat_map(|date| date.iter_days())
        .filter(|date| working_day(*date) && options.blocked_dates.binary_search(date).is_err())
        .take(3)
        .map(|date| {
            let weekday = labels[date.weekday().num_days_from_monday() as usize];
            json!({
                "value": date.to_string(),
                "label": format!("{weekday} {}. {}.", date.day(), date.month())
            })
        })
        .collect();
    Ok(Json(json!({
        "dates": dates,
        "slots": options.delivery_slots,
        "postal_slots": options.postal_slots,
        "blocked_dates": options.blocked_dates,
        "order_lead_days": options.order_lead_days,
        "order_cutoff_time": options.order_cutoff_time
    })))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CartItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<String>,
    product_id: i64,
    quantity: i32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OrderInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fulfillment_method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pickup_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    team_order_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    team_revision: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    billing: Option<customer::BillingInput>,
    idempotency_key: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    terms_version: Option<i64>,
    email: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    organization: String,
    #[serde(default)]
    street: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    postal_code: String,
    #[serde(default)]
    notes: String,
    delivery_date: NaiveDate,
    delivery_slot: String,
    payment_method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payment_environment: Option<String>,
    items: Vec<CartItem>,
    expected_total_cents: i64,
}

impl OrderInput {
    fn is_pickup(&self) -> bool {
        self.fulfillment_method.as_deref() == Some("pickup")
    }

    fn normalize(&mut self) -> ApiResult<()> {
        match self.fulfillment_method.as_deref() {
            None | Some("delivery") => self.fulfillment_method = None,
            Some("pickup") => (),
            _ => return Err(ApiError::bad_request("Vyberte doručení nebo osobní odběr.")),
        }
        if self.is_pickup() {
            if !self.pickup_version.is_some_and(|version| version > 0) {
                return Err(ApiError::bad_request("Potvrďte aktuální odběrné místo."));
            }
            self.street.clear();
            self.city.clear();
            self.postal_code.clear();
        } else if self.pickup_version.is_some() {
            return Err(ApiError::bad_request(
                "Verze odběrného místa patří pouze k osobnímu odběru.",
            ));
        }
        self.email = email(&self.email)?;
        self.name = clean(&self.name, "jméno", 200, false)?;
        self.phone = clean(&self.phone, "telefon", 40, false)?;
        self.organization = clean(&self.organization, "firma", 200, false)?;
        self.street = clean(&self.street, "ulice a číslo", 250, !self.is_pickup())?;
        self.city = clean(&self.city, "obec", 100, !self.is_pickup())?;
        self.notes = clean(&self.notes, "poznámka k objednávce", 2000, false)?;
        if !self.is_pickup() {
            self.postal_code = normalize_postal_code(&self.postal_code)?;
        }
        if !matches!(
            self.payment_method.as_str(),
            "card" | "card_on_delivery" | "cash_on_delivery"
        ) {
            return Err(ApiError::bad_request(
                "Vyberte platbu online nebo při převzetí.",
            ));
        }
        if self.items.is_empty() || self.items.len() > 50 {
            return Err(ApiError::bad_request(
                "Košík musí obsahovat 1 až 50 různých produktů.",
            ));
        }
        let mut ids = HashSet::new();
        if self
            .items
            .iter()
            .any(|item| item.product_id <= 0 || item.quantity < 1 || !ids.insert(item.product_id))
        {
            return Err(ApiError::bad_request(
                "Neplatné nebo duplicitní položky košíku. Množství musí být kladné celé číslo.",
            ));
        }
        self.items.sort_by_key(|i| i.product_id);
        if !(0..=MAX_TOTAL).contains(&self.expected_total_cents) {
            return Err(ApiError::bad_request("Neplatná očekávaná cena."));
        }
        if self.idempotency_key.is_nil() {
            return Err(ApiError::bad_request("Neplatný identifikátor požadavku."));
        }
        Ok(())
    }

    // Apply new contact requirements only to new orders. An exact retry of an
    // existing order may still have the empty fields accepted by older versions.
    fn validate_contact(&self) -> ApiResult<()> {
        if self.name.is_empty() {
            return Err(ApiError::bad_request("Vyplňte prosím jméno příjemce."));
        }
        if !self.phone.bytes().any(|c| c.is_ascii_digit()) {
            return Err(ApiError::bad_request(
                "Vyplňte prosím kontaktní telefonní číslo.",
            ));
        }
        Ok(())
    }

    fn validate_delivery(
        &self,
        slots: &[String],
        window: &OrderWindow,
        now: DateTime<Utc>,
    ) -> ApiResult<()> {
        if window
            .earliest(now)
            .is_none_or(|first| self.delivery_date < first)
            || !working_day(self.delivery_date)
            || !slots.contains(&self.delivery_slot)
        {
            return Err(ApiError::bad_request(if self.is_pickup() {
                "Zvolte dostupný den a čas osobního odběru."
            } else {
                "Zvolte dostupný den a čas doručení."
            }));
        }
        Ok(())
    }
}

#[derive(Serialize, FromRow)]
struct Order {
    id: Uuid,
    fulfillment_method: String,
    pickup_location: Option<Value>,
    terms_version: Option<i64>,
    number: String,
    email: String,
    name: String,
    phone: String,
    organization: String,
    street: String,
    city: String,
    postal_code: String,
    notes: String,
    delivery_date: NaiveDate,
    delivery_slot: String,
    payment_method: String,
    status: String,
    payment_status: String,
    subtotal_cents: i64,
    delivery_fee_cents: i64,
    total_cents: i64,
    version: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    // Populate only in authenticated administrator detail, never public replies.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    created_from_ip: Option<Option<String>>,
    #[sqlx(skip)]
    items: Vec<OrderItem>,
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<Vec<OrderHistory>>,
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    online_payment: Option<OnlinePayment>,
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_expires_at: Option<DateTime<Utc>>,
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    online_cancellable: Option<bool>,
}

#[derive(Serialize, FromRow)]
struct OnlinePayment {
    state: String,
    expires_at: DateTime<Utc>,
    checked_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    cancellable: bool,
    #[sqlx(skip)]
    receipt: Option<PaymentReceipt>,
}

#[derive(Serialize, FromRow)]
struct PaymentReceipt {
    transaction_id: String,
    session_id: String,
    amount_cents: i64,
    currency: String,
    verified_at: DateTime<Utc>,
}

#[derive(Serialize, FromRow)]
struct OrderItem {
    variant: Option<String>,
    #[serde(skip)]
    order_id: Uuid,
    product_id: i64,
    name: String,
    quantity: i32,
    unit_price_cents: i64,
    total_cents: i64,
}

#[derive(Serialize, FromRow)]
struct OrderHistory {
    status: String,
    payment_status: String,
    created_at: DateTime<Utc>,
    changed_by: Option<Uuid>,
}

async fn attach_items(conn: &mut PgConnection, orders: &mut [Order]) -> ApiResult<()> {
    if orders.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = orders.iter().map(|o| o.id).collect();
    let items: Vec<OrderItem> = sqlx::query_as("SELECT order_id,product_id,name,quantity,unit_price_cents,total_cents,variant FROM order_items WHERE order_id=ANY($1) ORDER BY id")
        .bind(&ids).fetch_all(&mut *conn).await?;
    let online_ids: Vec<_> = orders
        .iter()
        .filter(|order| order.payment_method == "card")
        .map(|order| order.id)
        .collect();
    let mut deadlines: HashMap<Uuid, DateTime<Utc>> = if online_ids.is_empty() {
        HashMap::new()
    } else {
        sqlx::query_as::<_, (Uuid, DateTime<Utc>)>(
            "SELECT order_id,expires_at FROM payment_attempts WHERE order_id=ANY($1)",
        )
        .bind(&online_ids)
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .collect()
    };
    let mut grouped: HashMap<Uuid, Vec<OrderItem>> = HashMap::new();
    for item in items {
        grouped.entry(item.order_id).or_default().push(item);
    }
    for order in orders {
        order.items = grouped.remove(&order.id).unwrap_or_default();
        order.payment_expires_at = deadlines.remove(&order.id);
    }
    Ok(())
}

async fn read_order(conn: &mut PgConnection, id: Uuid, history: bool) -> ApiResult<Order> {
    let mut order: Order = sqlx::query_as("SELECT * FROM orders WHERE id=$1")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found("Objednávka neexistuje."))?;
    attach_items(conn, std::slice::from_mut(&mut order)).await?;
    if history {
        order.created_from_ip = Some(
            sqlx::query_scalar("SELECT host(created_from_ip) FROM orders WHERE id=$1")
                .bind(id)
                .fetch_one(&mut *conn)
                .await?,
        );
        order.history = Some(sqlx::query_as("SELECT status,payment_status,created_at,changed_by FROM order_history WHERE order_id=$1 ORDER BY id")
            .bind(id).fetch_all(&mut *conn).await?);
        if order.payment_method == "card" {
            order.online_payment = sqlx::query_as("SELECT state,expires_at,checked_at,last_error,(state IN ('failed','expired') AND checked_at IS NOT NULL) AS cancellable FROM payment_attempts WHERE order_id=$1")
                .bind(id).fetch_optional(&mut *conn).await?;
            if let Some(payment) = &mut order.online_payment {
                payment.receipt = sqlx::query_as("SELECT transaction_id,session_id,amount_cents,currency,verified_at FROM payment_receipts WHERE order_id=$1")
                    .bind(id).fetch_optional(&mut *conn).await?;
            }
        }
    }
    Ok(order)
}

fn delivery_fee(subtotal: i64, settings: &Settings) -> i64 {
    if settings
        .free_delivery_from_cents
        .is_some_and(|threshold| subtotal >= threshold)
    {
        0
    } else {
        settings.delivery_fee_cents
    }
}

#[derive(Deserialize)]
struct OrderQuery {
    #[serde(default)]
    verify_only: bool,
}

async fn create_order(
    State(state): State<AppState>,
    Query(query): Query<OrderQuery>,
    headers: HeaderMap,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    Json(mut input): Json<OrderInput>,
) -> ApiResult<Json<Order>> {
    input.normalize()?;
    let user = auth::current_user(&state, &headers).await?;
    let actor_id = user.as_ref().map(|u| u.id);
    let payload =
        serde_json::to_value(&input).map_err(|_| ApiError::bad_request("Neplatná objednávka."))?;
    let mut tx = state.pool.begin().await?;
    // Serializes retries even before the unique idempotency row exists.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(input.idempotency_key.to_string())
        .execute(&mut *tx)
        .await?;
    if let Some((id, previous)) = sqlx::query_as::<_, (Uuid, Value)>(
        "SELECT id,request_payload FROM orders WHERE idempotency_key=$1",
    )
    .bind(input.idempotency_key)
    .fetch_optional(&mut *tx)
    .await?
    {
        if previous != payload {
            return Err(ApiError::conflict(
                "Tento identifikátor již patří jiné objednávce.",
            ));
        }
        let order = read_order(&mut tx, id, false).await?;
        tx.commit().await?;
        return Ok(Json(order));
    }
    if query.verify_only {
        return Err(ApiError::conflict("Původní objednávka nebyla nalezena."));
    }
    input.validate_contact()?;
    // The email identifies the customer, while only a verified session grants access.
    // Keep this in the order transaction so failed checkouts cannot create accounts.
    let created_user: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO users(id,email) VALUES ($1,$2) ON CONFLICT(email) DO NOTHING RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(&input.email)
    .fetch_optional(&mut *tx)
    .await?;
    // Use a new READ COMMITTED snapshot after a concurrent insert finishes.
    // Updating the unique email here would block foreign-key checks in catalog edits.
    let user_id = match created_user {
        Some(id) => id,
        None => {
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE email=$1")
                .bind(&input.email)
                .fetch_one(&mut *tx)
                .await?
        }
    };

    if input.team_order_id.is_some() != input.team_revision.is_some() {
        return Err(ApiError::bad_request(
            "Přeneste týmovou objednávku znovu v aktuální verzi.",
        ));
    }
    if let Some(team_id) = input.team_order_id {
        let organizer = user.as_ref().ok_or_else(|| {
            ApiError::unauthorized("Přihlaste se jako organizátor týmové objednávky.")
        })?;
        if organizer.email != input.email {
            return Err(ApiError::bad_request(
                "Týmovou objednávku odešlete pod e-mailem přihlášeného organizátora.",
            ));
        }
        team_orders::lock_checkout(&mut tx, team_id, actor_id, input.team_revision.unwrap_or(0))
            .await?;
    }

    let accepted_terms = terms::accepted_for_checkout(&mut tx, input.terms_version).await?;
    let created_from_ip = client_ip::from_request(
        &headers,
        peer.map(|Extension(ConnectInfo(address))| address.ip()),
        state.config.trust_caddy_client_ip,
    )?;
    let online = input.payment_method == "card";
    if online && !crate::payments::settings::checkout_enabled(&state.config) {
        return Err(ApiError::conflict(
            "Online platba momentálně není dostupná.",
        ));
    }
    let settings: Settings = sqlx::query_as("SELECT * FROM shop_settings WHERE id=1 FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    let order_window = settings.order_window()?;
    // The settings lock orders checkout against both blocking and reopening a date.
    let blocked: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM blocked_order_dates WHERE date=$1)")
            .bind(input.delivery_date)
            .fetch_one(&mut *tx)
            .await?;
    if blocked {
        return Err(ApiError::conflict(
            "Zvolený den už nepřijímá objednávky. Vyberte prosím jiný termín.",
        ));
    }
    if (input.payment_method == "card_on_delivery"
        && settings.card_on_delivery_enabled != Some(true))
        || (input.payment_method == "cash_on_delivery"
            && settings.cash_on_delivery_enabled != Some(true))
    {
        return Err(ApiError::conflict(
            "Zvolený způsob platby při převzetí už není dostupný.",
        ));
    }
    let pickup = if input.is_pickup() {
        Some(pickup::for_checkout(&mut tx, input.pickup_version).await?)
    } else {
        None
    };
    let slots: Vec<String> = if let Some(pickup) = &pickup {
        pickup.slots.clone()
    } else {
        sqlx::query_scalar(
            "SELECT COALESCE(delivery_slots, $2) FROM delivery_areas WHERE postal_code=$1 AND active",
        )
        .bind(&input.postal_code)
        .bind(&settings.delivery_slots)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::bad_request(
            "Na zadané PSČ momentálně nerozvážíme. Zadejte adresu v podporované oblasti rozvozu.",
        ))?
    };
    input.validate_delivery(&slots, &order_window, Utc::now())?;
    let ids: Vec<_> = input.items.iter().map(|i| i.product_id).collect();
    // The stable lock order prevents concurrent checkouts from overselling or deadlocking.
    let products: Vec<Product> =
        sqlx::query_as("SELECT * FROM products WHERE id=ANY($1) ORDER BY id FOR UPDATE")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    let by_id: BTreeMap<i64, Product> = products.into_iter().map(|p| (p.id, p)).collect();
    let mut subtotal: i64 = 0;
    let mut banquet_quantity: i64 = 0;
    for item in &input.items {
        let product = by_id
            .get(&item.product_id)
            .filter(|p| p.active)
            .ok_or_else(|| {
                ApiError::conflict("Některý produkt již není v nabídce. Aktualizujte košík.")
            })?;
        if (!product.variants.is_empty()
            && !item
                .variant
                .as_ref()
                .is_some_and(|v| product.variants.contains(v)))
            || (product.variants.is_empty() && item.variant.is_some())
        {
            return Err(ApiError::conflict(format!(
                "Vyberte dostupnou variantu produktu {}.",
                product.name
            )));
        }
        if !product.banquet && item.quantity > 99 {
            return Err(ApiError::bad_request(format!(
                "U běžného zboží {} lze objednat nejvýše 99 kusů.",
                product.name
            )));
        }
        if item.quantity < product.minimum_quantity {
            return Err(ApiError::conflict(format!(
                "Minimální odběr u položky {} je {} ks.",
                product.name, product.minimum_quantity
            )));
        }
        if product.stock.is_some_and(|stock| stock < item.quantity) {
            return Err(ApiError::conflict(format!(
                "Produkt {} není dostupný v požadovaném množství.",
                product.name
            )));
        }
        if product.banquet {
            banquet_quantity = banquet_quantity
                .checked_add(i64::from(item.quantity))
                .ok_or_else(|| ApiError::bad_request("Příliš mnoho banketního pečiva."))?;
        }
        subtotal = subtotal
            .checked_add(product.price_cents * i64::from(item.quantity))
            .filter(|sum| *sum <= MAX_TOTAL)
            .ok_or_else(|| ApiError::bad_request("Objednávka překračuje maximální částku."))?;
    }
    validate_banquet_quantity(
        banquet_quantity,
        settings.banquet_minimum_quantity.unwrap_or(30),
    )?;
    let fee = if input.is_pickup() {
        0
    } else {
        delivery_fee(subtotal, &settings)
    };
    let total = subtotal
        .checked_add(fee)
        .filter(|v| *v <= MAX_TOTAL)
        .ok_or_else(|| ApiError::bad_request("Objednávka překračuje maximální částku."))?;
    if total != input.expected_total_cents {
        return Err(ApiError::conflict(
            "Cena objednávky se změnila. Aktualizujte košík a potvrďte aktuální cenu.",
        ));
    }
    if online && total == 0 {
        return Err(ApiError::bad_request(
            "Objednávku s nulovou částkou potvrďte s platbou při převzetí.",
        ));
    }
    // Counters share this transaction, so replays and rejected orders do not consume limits.
    for (key, limit) in [
        ("checkout:global".to_owned(), 500_i32),
        (format!("checkout:{}", auth::token_hash(&input.email)), 20),
    ] {
        let count: i32 = sqlx::query_scalar("INSERT INTO request_limits(key) VALUES ($1) ON CONFLICT(key) DO UPDATE SET requests=CASE WHEN request_limits.window_start < now()-interval '1 hour' THEN 1 ELSE request_limits.requests+1 END,window_start=CASE WHEN request_limits.window_start < now()-interval '1 hour' THEN now() ELSE request_limits.window_start END RETURNING requests")
            .bind(key).fetch_one(&mut *tx).await?;
        if count > limit {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Přijímání objednávek je dočasně omezeno. Zkuste to prosím později.",
            ));
        }
    }
    let id = Uuid::new_v4();
    let initial_status = if online { "awaiting_payment" } else { "new" };
    let pickup_location = pickup.as_ref().map(pickup::Settings::snapshot);
    let (street, city, postal_code) = pickup
        .as_ref()
        .map(|p| (&p.street, &p.city, &p.postal_code))
        .unwrap_or((&input.street, &input.city, &input.postal_code));
    sqlx::query("INSERT INTO orders(id,idempotency_key,request_payload,user_id,email,name,phone,organization,street,city,postal_code,notes,delivery_date,delivery_slot,payment_method,subtotal_cents,delivery_fee_cents,total_cents,status,created_from_ip,terms_version,fulfillment_method,pickup_location) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20::text::inet,$21,$22,$23)")
        .bind(id).bind(input.idempotency_key).bind(payload).bind(user_id).bind(&input.email)
        .bind(&input.name).bind(&input.phone).bind(&input.organization).bind(street)
        .bind(city).bind(postal_code).bind(&input.notes).bind(input.delivery_date)
        .bind(&input.delivery_slot).bind(&input.payment_method).bind(subtotal).bind(fee).bind(total)
        .bind(initial_status).bind(created_from_ip).bind(accepted_terms.version)
        .bind(if input.is_pickup() { "pickup" } else { "delivery" }).bind(pickup_location)
        .execute(&mut *tx).await?;
    if let Some(team_id) = input.team_order_id {
        team_orders::claim_checkout(
            &mut tx,
            team_id,
            actor_id,
            id,
            input.team_revision.unwrap_or(0),
        )
        .await?;
    }
    customer::save_checkout_billing(&mut tx, id, input.billing.as_ref()).await?;
    for item in &input.items {
        let product = &by_id[&item.product_id];
        let item_name = item
            .variant
            .as_ref()
            .map(|v| format!("{} ({v})", product.name))
            .unwrap_or_else(|| product.name.clone());
        sqlx::query("INSERT INTO order_items(order_id,product_id,name,quantity,unit_price_cents,total_cents,tracked_stock,variant) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(id).bind(product.id).bind(&item_name).bind(item.quantity).bind(product.price_cents)
            .bind(product.price_cents * i64::from(item.quantity)).bind(product.stock.is_some()).bind(&item.variant).execute(&mut *tx).await?;
        if product.stock.is_some() {
            sqlx::query(
                "UPDATE products SET stock=stock-$2,version=version+1,updated_at=now() WHERE id=$1",
            )
            .bind(product.id)
            .bind(item.quantity)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query("INSERT INTO order_history(order_id,status,payment_status,changed_by) VALUES ($1,$2,'unpaid',$3)")
        .bind(id).bind(initial_status).bind(actor_id).execute(&mut *tx).await?;
    if online {
        crate::payments::enqueue_configured(
            &mut tx,
            id,
            &state,
            user.as_ref().is_some_and(|user| user.is_admin),
            input.payment_environment.as_deref(),
        )
        .await?;
    }
    let order = read_order(&mut tx, id, false).await?;
    if order.number.starts_with("TEST-") {
        input.validate_delivery(&slots, &order_window, Utc::now())?;
        tx.commit().await?;
        return Ok(Json(order));
    }
    let summary = order_summary(&order);
    let terms_copy = accepted_terms.email_copy();
    let requested_time = requested_time_note(&order);
    if online {
        mail::enqueue(&mut tx, &order.email, &format!("Objednávka {} čeká na zaplacení", order.number),
            &format!("Objednávku jsme uložili a čekáme na potvrzení online platby. K vyřízení ji přijmeme až po úspěšné úhradě. Platbu dokončete v platební bráně otevřené z objednávky.\n\n{summary}\n\nPokud už jste zaplatili, další platbu neprovádějte a vyčkejte na potvrzení. S dotazy napište na {} a uveďte číslo objednávky.{terms_copy}", settings.order_email)).await?;
    } else {
        let order_email = mail::enqueue_order_notification(
            &mut tx,
            &format!("Nová objednávka {}", order.number),
            &format!(
                "Nová objednávka k vyřízení.\n\n{summary}\n\nAdministrace: {}/admin/",
                state.config.public_url.trim_end_matches('/')
            ),
        )
        .await?;
        mail::enqueue(&mut tx, &order.email, &format!("Přijali jsme objednávku {}", order.number),
            &format!("Děkujeme za objednávku. Přijali jsme ji ke zpracování.\n{requested_time}\n\n{summary}\n\nPotřebujete něco změnit? Napište nám na {order_email} a uveďte číslo objednávky.{terms_copy}")).await?;
    }
    // Stock or rate-limit locks may delay checkout past the Prague cutoff.
    // Recheck the clock before committing any changes for this new order.
    input.validate_delivery(&slots, &order_window, Utc::now())?;
    tx.commit().await?;
    Ok(Json(order))
}

fn money(cents: i64) -> String {
    format!("{},{:02} Kč", cents / 100, cents % 100)
}

// The caller keeps restoration and the terminal order transition in one transaction.
async fn restore_order_stock(conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
    let restored: bool =
        sqlx::query_scalar("SELECT stock_restored FROM orders WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    if restored {
        return Ok(());
    }
    // Restore only quantities deducted at checkout. Unlimited stock stays unlimited.
    let items: Vec<(i64, i32)> = sqlx::query_as("SELECT product_id,quantity FROM order_items WHERE order_id=$1 AND tracked_stock ORDER BY product_id")
        .bind(id).fetch_all(&mut *conn).await?;
    for (product_id, quantity) in items {
        let stock: Option<i32> =
            sqlx::query_scalar("SELECT stock FROM products WHERE id=$1 FOR UPDATE")
                .bind(product_id)
                .fetch_one(&mut *conn)
                .await?;
        if let Some(stock) = stock {
            if stock > MAX_STOCK - quantity {
                return Err(ApiError::conflict(
                    "Zásoba po vrácení překračuje limit. Upravte skladové množství.",
                ));
            }
            sqlx::query(
                "UPDATE products SET stock=stock+$2,version=version+1,updated_at=now() WHERE id=$1",
            )
            .bind(product_id)
            .bind(quantity)
            .execute(&mut *conn)
            .await?;
        }
    }
    sqlx::query("UPDATE orders SET stock_restored=true WHERE id=$1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

// Called in the maintenance transaction after its deadline check and payment-attempt lock.
pub(crate) async fn expire_unpaid_order(conn: &mut PgConnection, id: Uuid) -> ApiResult<bool> {
    let Some(order) = sqlx::query_as::<_, Order>("SELECT * FROM orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(false);
    };
    if order.payment_method != "card"
        || order.status != "awaiting_payment"
        || order.payment_status != "unpaid"
    {
        return Ok(false);
    }
    let has_receipt: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM payment_receipts WHERE order_id=$1)")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    if has_receipt {
        return Ok(false);
    }
    restore_order_stock(conn, id).await?;
    sqlx::query("UPDATE orders SET status='expired',stock_restored=true,version=version+1,updated_at=now() WHERE id=$1")
        .bind(id).execute(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO order_history(order_id,status,payment_status) VALUES ($1,'expired','unpaid')",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    if order.number.starts_with("TEST-") {
        return Ok(true);
    }
    let order_email: String =
        sqlx::query_scalar("SELECT order_email FROM shop_settings WHERE id=1")
            .fetch_one(&mut *conn)
            .await?;
    mail::enqueue(conn, &order.email, &format!("Objednávka {}: Vypršela", order.number),
        &format!("Vypršela lhůta pro online zaplacení objednávky {}. Objednávku už nepřijmeme k vyřízení a rezervované zboží jsme uvolnili.\n\nPokud jste již zaplatili, další platbu neprovádějte. Napište na {} a uveďte číslo objednávky, abychom mohli přijatou platbu prověřit.\n\nPokud jste nezaplatili a máte o zboží zájem, vytvořte novou objednávku.", order.number, order_email)).await?;
    Ok(true)
}

// A successful sandbox transaction on the live shop releases the stock without
// moving the order into fulfilment. The provider may confirm the same test again.
pub(crate) async fn complete_staging_test(conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
    let closed = sqlx::query("UPDATE orders SET status='cancelled',version=version+1,updated_at=now() WHERE id=$1 AND status='awaiting_payment' AND payment_status='unpaid' AND number LIKE 'TEST-%'")
        .bind(id).execute(&mut *conn).await?;
    if closed.rows_affected() == 1 {
        restore_order_stock(conn, id).await?;
        sqlx::query("INSERT INTO order_history(order_id,status,payment_status) VALUES ($1,'cancelled','unpaid')")
            .bind(id).execute(conn).await?;
    }
    Ok(())
}

// The caller must hold a transaction containing the verified payment record.
// Repeated provider notifications cannot produce duplicate confirmations.
pub(crate) async fn payment_received(conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
    let old: Order = sqlx::query_as("SELECT * FROM orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found("Objednávka neexistuje."))?;
    if old.payment_method != "card" {
        return Err(ApiError::conflict(
            "Objednávka není určena k online platbě.",
        ));
    }
    if !has_matching_receipt(conn, &old).await? {
        return Err(ApiError::conflict(
            "Chybí ověřený záznam platby odpovídající částce objednávky.",
        ));
    }
    if old.payment_status == "refunded" {
        return Ok(());
    }
    if old.payment_status == "paid"
        && matches!(
            old.status.as_str(),
            "new" | "confirmed" | "out_for_delivery" | "delivered"
        )
    {
        return Ok(());
    }
    if old.status != "awaiting_payment" || old.payment_status != "unpaid" {
        return Err(ApiError::conflict(
            "Platbu nelze přiřadit k aktuálnímu stavu objednávky. Je nutná kontrola obsluhou.",
        ));
    }
    sqlx::query("UPDATE orders SET status='new',payment_status='paid',version=version+1,updated_at=now() WHERE id=$1")
        .bind(id).execute(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO order_history(order_id,status,payment_status) VALUES ($1,'new','paid')",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    let order = read_order(conn, id, false).await?;
    let summary = order_summary(&order);
    let terms_copy = terms::order_email_copy(conn, order.terms_version).await?;
    let handover = if order.fulfillment_method == "pickup" {
        "vyzvednutí"
    } else {
        "doručení"
    };
    let requested_time = requested_time_note(&order);
    let order_email = mail::enqueue_order_notification(conn, &format!("Zaplacená objednávka {} k vyřízení", order.number),
        &format!("Online platba byla ověřena. Objednávka je přijata k vyřízení. Při {handover} již nic nevybírejte.\n\n{summary}")).await?;
    mail::enqueue(conn, &order.email, &format!("Přijali jsme platbu a objednávku {}", order.number),
        &format!("Děkujeme, online platba byla přijata a objednávku jsme přijali ke zpracování. Při {handover} již nic neplatíte.\n{requested_time}\n\n{summary}\n\nPotřebujete něco změnit? Napište nám na {order_email} a uveďte číslo objednávky.{terms_copy}")).await?;
    Ok(())
}

fn requested_time_note(order: &Order) -> &'static str {
    if order.fulfillment_method == "pickup" {
        "Zvolený čas osobního odběru je požadované okno, které potvrdíme při vyřízení. Vyčkejte na zprávu, že je objednávka připravena k vyzvednutí."
    } else {
        "Zvolený čas doručení je požadované okno, které potvrdíme při vyřízení."
    }
}

fn pickup_details(order: &Order) -> String {
    let Some(location) = &order.pickup_location else {
        return String::new();
    };
    let name = location["name"].as_str().unwrap_or_default();
    let instructions = location["instructions"].as_str().unwrap_or_default();
    let parking = if location["parking_free"] == true {
        "\nParkování zdarma."
    } else {
        ""
    };
    format!(
        "\nOdběrné místo: {name}\nAdresa odběru: {}, {} {}\nPokyny k odběru: {instructions}{parking}",
        order.street, order.postal_code, order.city
    )
}

fn order_summary(order: &Order) -> String {
    let lines = order
        .items
        .iter()
        .map(|i| {
            format!(
                "{} × {} | {} / ks | {}",
                i.quantity,
                i.name,
                money(i.unit_price_cents),
                money(i.total_cents)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let pickup = order.fulfillment_method == "pickup";
    let payment = match (order.payment_method.as_str(), pickup) {
        ("card", _) => "Online kartou",
        ("card_on_delivery", true) => "Kartou při vyzvednutí",
        ("card_on_delivery", false) => "Kartou při doručení",
        (_, true) => "Hotově při vyzvednutí",
        (_, false) => "Hotově při doručení",
    };
    let total_label = if order.payment_status == "refunded" {
        "Celkem refundováno"
    } else if order.payment_status == "paid" {
        "Celkem uhrazeno"
    } else if order.payment_method == "card" {
        "Celkem k úhradě online"
    } else if pickup {
        "Celkem k úhradě při vyzvednutí"
    } else {
        "Celkem k úhradě při doručení"
    };
    let method_label = if pickup {
        "Osobní odběr"
    } else {
        "Doručení"
    };
    let fee_label = if pickup { "Osobní odběr" } else { "Doprava" };
    let notes_label = if pickup {
        "Poznámka k objednávce"
    } else {
        "Pokyny k doručení"
    };
    format!(
        "Objednávka: {}\n\n{}\n\nZboží: {}\n{}: {}\n{}: {}\nPlatba: {}\n\n{}: {} {}\nJméno: {}\nFirma: {}\nAdresa: {}, {} {}\nE-mail: {}\nTelefon: {}\n{}: {}{}",
        order.number,
        lines,
        money(order.subtotal_cents),
        fee_label,
        money(order.delivery_fee_cents),
        total_label,
        money(order.total_cents),
        payment,
        method_label,
        order.delivery_date,
        order.delivery_slot,
        order.name,
        order.organization,
        order.street,
        order.postal_code,
        order.city,
        order.email,
        order.phone,
        notes_label,
        order.notes,
        pickup_details(order)
    )
}

async fn my_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<Order>>> {
    let user = auth::require_user(&state, &headers).await?;
    let mut conn = state.pool.acquire().await?;
    let mut orders =
        sqlx::query_as("SELECT * FROM orders WHERE user_id=$1 ORDER BY created_at DESC LIMIT 100")
            .bind(user.id)
            .fetch_all(&mut *conn)
            .await?;
    attach_items(&mut conn, &mut orders).await?;
    Ok(Json(orders))
}

#[derive(Deserialize, Default)]
struct PageQuery {
    page: Option<i64>,
    status: Option<String>,
    q: Option<String>,
    delivery_date: Option<String>,
}

fn page_number(page: Option<i64>) -> ApiResult<i64> {
    match page.unwrap_or(1) {
        page @ 1..=1_000_000 => Ok(page),
        _ => Err(ApiError::bad_request("Neplatná stránka.")),
    }
}

async fn admin_orders(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    auth::require_admin(&state, &headers).await?;
    let page = page_number(query.page)?;
    let delivery_date = query
        .delivery_date
        .filter(|value| !value.is_empty())
        .map(|value| {
            NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                .ok()
                .filter(|date| {
                    (1..=9999).contains(&date.year())
                        && date.format("%Y-%m-%d").to_string() == value
                })
                .ok_or_else(|| ApiError::bad_request("Neplatný den doručení. Použijte RRRR-MM-DD."))
        })
        .transpose()?;
    let status = query.status.filter(|s| !s.is_empty());
    if status
        .as_ref()
        .is_some_and(|s| !STATUSES.contains(&s.as_str()))
    {
        return Err(ApiError::bad_request("Neplatný stav objednávky."));
    }
    let q = clean(query.q.as_deref().unwrap_or(""), "hledání", 200, false)?;
    // Literal matching keeps wildcard characters from expanding arbitrary searches.
    let q = format!(
        "%{}%",
        q.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let mut conn = state.pool.acquire().await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM orders WHERE ($1::text IS NULL OR status=$1) AND (number ILIKE $2 OR email ILIKE $2 OR name ILIKE $2 OR street ILIKE $2 OR city ILIKE $2) AND ($3::date IS NULL OR delivery_date=$3)")
        .bind(&status).bind(&q).bind(delivery_date).fetch_one(&mut *conn).await?;
    let mut orders = sqlx::query_as("SELECT orders.*, (SELECT state IN ('failed','expired') AND checked_at IS NOT NULL FROM payment_attempts WHERE order_id=orders.id) AS online_cancellable FROM orders WHERE ($1::text IS NULL OR status=$1) AND (number ILIKE $2 OR email ILIKE $2 OR name ILIKE $2 OR street ILIKE $2 OR city ILIKE $2) AND ($3::date IS NULL OR delivery_date=$3) ORDER BY created_at DESC,id DESC LIMIT 50 OFFSET $4")
        .bind(&status).bind(&q).bind(delivery_date).bind((page - 1) * 50).fetch_all(&mut *conn).await?;
    attach_items(&mut conn, &mut orders).await?;
    Ok(Json(json!({"orders":orders,"total":total,"page":page})))
}

async fn admin_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Order>> {
    auth::require_admin(&state, &headers).await?;
    let mut conn = state.pool.acquire().await?;
    Ok(Json(read_order(&mut conn, id, true).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderUpdate {
    status: String,
    payment_status: String,
    version: i64,
}

fn validate_transition(
    payment_method: &str,
    old_status: &str,
    old_payment: &str,
    input: &OrderUpdate,
) -> ApiResult<()> {
    if !STATUSES.contains(&input.status.as_str())
        || !matches!(
            input.payment_status.as_str(),
            "unpaid" | "paid" | "refunded"
        )
    {
        return Err(ApiError::bad_request(
            "Neplatný stav objednávky nebo platby.",
        ));
    }
    if matches!(old_status, "cancelled" | "delivered" | "expired") {
        return Err(ApiError::conflict(
            "Dokončenou, zrušenou nebo vypršelou objednávku nelze měnit.",
        ));
    }
    if old_payment == "refunded" || input.payment_status == "refunded" {
        if old_payment == "refunded"
            && input.payment_status == "refunded"
            && (input.status == old_status || input.status == "cancelled")
        {
            return Ok(());
        }
        return Err(ApiError::conflict(
            "Refundaci evidujte samostatně. Po vrácení platby lze objednávku pouze zrušit.",
        ));
    }
    if input.status == "expired" {
        return Err(ApiError::conflict(
            "Vypršení online objednávky nastavuje systém po uplynutí lhůty k zaplacení.",
        ));
    }
    if payment_method == "card" && old_payment != input.payment_status {
        return Err(ApiError::conflict(
            "Stav online platby může potvrdit pouze platební brána.",
        ));
    }
    if old_payment == "paid" && input.payment_status != "paid" {
        return Err(ApiError::conflict(
            "Uhrazenou objednávku nelze označit za neuhrazenou bez vrácení platby.",
        ));
    }
    if input.status == "cancelled" {
        if old_payment == "paid" || input.payment_status == "paid" {
            return Err(ApiError::conflict(
                "Uhrazenou objednávku nelze zrušit bez vyřešení vrácení platby.",
            ));
        }
        return Ok(());
    }
    if old_status == "awaiting_payment" {
        if payment_method == "card" && old_payment == "unpaid" && input.status == "awaiting_payment"
        {
            return Ok(());
        }
        return Err(ApiError::conflict(
            "Objednávku lze přijmout k vyřízení až po potvrzení online platby.",
        ));
    }
    if payment_method == "card" && old_payment != "paid" {
        return Err(ApiError::conflict(
            "Objednávku lze vyřizovat až po potvrzení online platby.",
        ));
    }
    let next = match old_status {
        "new" => "confirmed",
        "confirmed" => "out_for_delivery",
        "out_for_delivery" => "delivered",
        _ => return Err(ApiError::conflict("Neplatný přechod stavu.")),
    };
    if input.status != old_status && input.status != next {
        return Err(ApiError::conflict(
            "Stavy objednávky je nutné měnit postupně.",
        ));
    }
    if old_payment != "paid"
        && input.payment_status == "paid"
        && input.status != "out_for_delivery"
        && input.status != "delivered"
    {
        return Err(ApiError::conflict(
            "Platbu při převzetí lze potvrdit až po přípravě objednávky k předání.",
        ));
    }
    if input.status == "delivered" && input.payment_status != "paid" {
        return Err(ApiError::conflict(
            "Při dokončení objednávky potvrďte také přijetí platby.",
        ));
    }
    Ok(())
}

fn status_label(status: &str) -> &'static str {
    match status {
        "awaiting_payment" => "Čeká na zaplacení",
        "confirmed" => "Potvrzena",
        "out_for_delivery" => "Na cestě",
        "delivered" => "Doručena",
        "cancelled" => "Zrušena",
        "expired" => "Vypršela",
        _ => "Přijata",
    }
}

async fn update_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(input): Json<OrderUpdate>,
) -> ApiResult<Json<Order>> {
    let admin = auth::require_admin(&state, &headers).await?;
    let mut tx = state.pool.begin().await?;
    let old = lock_order(&mut tx, id).await?;
    apply_order_update(&mut tx, admin.id, &old, &input).await?;
    let order = read_order(&mut tx, id, true).await?;
    tx.commit().await?;
    Ok(Json(order))
}

async fn lock_order(conn: &mut PgConnection, id: Uuid) -> ApiResult<Order> {
    sqlx::query_as("SELECT * FROM orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| ApiError::not_found("Objednávka neexistuje."))
}

async fn has_matching_receipt(conn: &mut PgConnection, order: &Order) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM payment_receipts WHERE order_id=$1 AND amount_cents=$2 AND currency='CZK')",
    )
    .bind(order.id)
    .bind(order.total_cents)
    .fetch_one(conn)
    .await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefundConfirmation {
    version: i64,
}

async fn record_refund(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(input): Json<RefundConfirmation>,
) -> ApiResult<Json<Order>> {
    let admin = auth::require_admin(&state, &headers).await?;
    let mut tx = state.pool.begin().await?;
    let old = lock_order(&mut tx, id).await?;
    if old.version != input.version {
        return Err(ApiError::conflict(
            "Objednávka se mezitím změnila. Načtěte aktuální údaje.",
        ));
    }
    if old.payment_status != "refunded" {
        let online = old.payment_method == "card";
        // A late verified online receipt can belong to a closed, still unpaid order.
        let closed_online = online && matches!(old.status.as_str(), "expired" | "cancelled");
        if old.number.starts_with("TEST-")
            || (old.payment_status != "paid" && !closed_online)
            || (online && !has_matching_receipt(&mut tx, &old).await?)
        {
            return Err(ApiError::conflict(
                "Refundaci lze evidovat pouze u skutečně uhrazené objednávky.",
            ));
        }
        sqlx::query("UPDATE orders SET payment_status='refunded',version=version+1,updated_at=now() WHERE id=$1")
            .bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO order_history(order_id,status,payment_status,changed_by) VALUES ($1,$2,'refunded',$3)")
            .bind(id).bind(&old.status).bind(admin.id).execute(&mut *tx).await?;
        if online {
            // The original charge stays verified. Retire any late-payment review
            // and its worker lease so a delayed result cannot reopen this order.
            sqlx::query("UPDATE payment_attempts SET state='paid',last_error=NULL,lease_id=NULL,lease_until=NULL,checkout_url=NULL WHERE order_id=$1")
                .bind(id).execute(&mut *tx).await?;
        }
    }
    let order = read_order(&mut tx, id, true).await?;
    tx.commit().await?;
    Ok(Json(order))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectedOrder {
    id: Uuid,
    version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BulkStatus {
    orders: Vec<SelectedOrder>,
    from_status: String,
    status: String,
    #[serde(default)]
    confirm_payments: bool,
}

async fn bulk_order_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<BulkStatus>,
) -> ApiResult<Json<Value>> {
    let admin = auth::require_admin(&state, &headers).await?;
    let versions: BTreeMap<_, _> = input.orders.iter().map(|o| (o.id, o.version)).collect();
    if versions.is_empty()
        || versions.len() > 50
        || versions.len() != input.orders.len()
        || input.from_status == input.status
        || !STATUSES.contains(&input.from_status.as_str())
    {
        return Err(ApiError::bad_request(
            "Vyberte až 50 různých objednávek a nový společný stav.",
        ));
    }
    let ids: Vec<_> = versions.keys().copied().collect();
    let mut tx = state.pool.begin().await?;
    let orders: Vec<Order> =
        sqlx::query_as("SELECT * FROM orders WHERE id=ANY($1) ORDER BY id FOR UPDATE")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    if orders.len() != ids.len()
        || orders.iter().any(|order| {
            order.status != input.from_status || versions.get(&order.id) != Some(&order.version)
        })
    {
        return Err(ApiError::conflict(
            "Objednávky se změnily nebo nemají stejný výchozí stav.",
        ));
    }
    if input.status == "cancelled" {
        lock_stock_for_restoration(&mut tx, &ids).await?;
    }
    for order in &orders {
        let collecting = input.status == "delivered"
            && order.payment_status == "unpaid"
            && order.payment_method != "card";
        if collecting && !input.confirm_payments {
            return Err(ApiError::conflict(
                "Pro dokončení potvrďte přijetí všech plateb při převzetí.",
            ));
        }
        let update = OrderUpdate {
            status: input.status.clone(),
            payment_status: if collecting {
                "paid".to_owned()
            } else {
                order.payment_status.clone()
            },
            version: order.version,
        };
        apply_order_update(&mut tx, admin.id, order, &update).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "updated": orders.len() })))
}

// Reserve all affected stock rows in checkout order before restoring a set of orders.
async fn lock_stock_for_restoration(conn: &mut PgConnection, ids: &[Uuid]) -> ApiResult<()> {
    sqlx::query("SELECT id FROM products WHERE id IN (SELECT product_id FROM order_items WHERE order_id=ANY($1) AND tracked_stock) ORDER BY id FOR UPDATE")
        .bind(ids).fetch_all(conn).await?;
    Ok(())
}

async fn apply_order_update(
    conn: &mut PgConnection,
    admin_id: Uuid,
    old: &Order,
    input: &OrderUpdate,
) -> ApiResult<()> {
    if old.version != input.version {
        return Err(ApiError::conflict(
            "Objednávka se mezitím změnila. Načtěte aktuální údaje.",
        ));
    }
    validate_transition(&old.payment_method, &old.status, &old.payment_status, input)?;
    if old.status == input.status && old.payment_status == input.payment_status {
        return Ok(());
    }
    if input.status == "cancelled"
        && old.payment_method == "card"
        && old.payment_status != "refunded"
        && !crate::payments::can_cancel(conn, old.id).await?
    {
        return Err(ApiError::conflict(
            "Online platba ještě může být dokončena. Objednávku lze zrušit až po ověřeném ukončení platby.",
        ));
    }
    persist_order_update(conn, admin_id, old, input, None).await
}

async fn persist_order_update(
    conn: &mut PgConnection,
    admin_id: Uuid,
    old: &Order,
    input: &OrderUpdate,
    blocked_date_id: Option<i64>,
) -> ApiResult<()> {
    let id = old.id;
    if input.status == "cancelled" {
        restore_order_stock(conn, id).await?;
    }
    sqlx::query("UPDATE orders SET status=$2,payment_status=$3,version=version+1,updated_at=now(),stock_restored=($2='cancelled'),cancelled_for_block=$4 WHERE id=$1")
        .bind(id).bind(&input.status).bind(&input.payment_status).bind(blocked_date_id).execute(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO order_history(order_id,status,payment_status,changed_by) VALUES ($1,$2,$3,$4)",
    )
    .bind(id)
    .bind(&input.status)
    .bind(&input.payment_status)
    .bind(admin_id)
    .execute(&mut *conn)
    .await?;
    if old.status != input.status && !old.number.starts_with("TEST-") {
        let pickup = old.fulfillment_method == "pickup";
        let label = match (pickup, input.status.as_str()) {
            (true, "out_for_delivery") => "Připravena k vyzvednutí",
            (true, "delivered") => "Vyzvednuta",
            _ => status_label(&input.status),
        };
        let payment_note = if input.payment_status == "refunded" {
            "Platba byla vrácena v plné výši."
        } else if blocked_date_id.is_some() && input.payment_status == "paid" {
            mail::enqueue_order_notification(
                conn,
                &format!("Vrácení platby za zrušenou objednávku {}", old.number),
                &format!("Kvůli zablokování termínu {} byla zrušena zaplacená objednávka {}. Vraťte zákazníkovi {} a vrácení potvrďte v detailu objednávky.",
                    old.delivery_date, old.number, money(old.total_cents)),
            ).await?;
            "Vaši platbu evidujeme. Vrácení částky vyřídí obsluha."
        } else if input.payment_status == "paid" {
            "Platba byla přijata."
        } else if input.status == "cancelled" {
            "Objednávka byla zrušena. Nic neplaťte."
        } else if pickup {
            "Platíte až při vyzvednutí."
        } else {
            "Platíte až při doručení."
        };
        let method_label = if pickup {
            "Požadovaný osobní odběr"
        } else {
            "Požadované doručení"
        };
        let location = pickup_details(old);
        let reason = if blocked_date_id.is_some() {
            "Obchod uzavřel vybraný termín.\n"
        } else {
            ""
        };
        mail::enqueue(conn, &old.email, &format!("Objednávka {}: {}", old.number, label),
            &format!("Vaše objednávka {} má nový stav: {}.\n{reason}{}\n{method_label}: {} {}\nCelková částka: {}{location}\n\nDěkujeme.",old.number,label,payment_note,old.delivery_date,old.delivery_slot,money(old.total_cents))).await?;
    }
    Ok(())
}

#[derive(Serialize, FromRow)]
struct Customer {
    id: Uuid,
    email: String,
    is_admin: bool,
    created_at: DateTime<Utc>,
    order_count: i64,
}

async fn customers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    auth::require_admin(&state, &headers).await?;
    let page = page_number(query.page)?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&state.pool)
        .await?;
    let customers: Vec<Customer> = sqlx::query_as("SELECT u.id,u.email,u.is_admin,u.created_at,(SELECT count(*) FROM orders o WHERE o.user_id=u.id) AS order_count FROM users u ORDER BY u.created_at DESC,u.id DESC LIMIT 50 OFFSET $1")
        .bind((page - 1) * 50).fetch_all(&state.pool).await?;
    Ok(Json(
        json!({"customers":customers,"total":total,"page":page}),
    ))
}

pub async fn seed(pool: &PgPool, order_email: &str) -> ApiResult<()> {
    initialize(pool, order_email, true).await
}

/// Production initializes settings but never inserts demonstration products.
pub async fn initialize(pool: &PgPool, order_email: &str, seed_demo: bool) -> ApiResult<()> {
    let order_email = email(order_email)?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(541847121)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO shop_settings(id,delivery_fee_cents,free_delivery_from_cents,order_email) VALUES (1,4900,35000,$1) ON CONFLICT (id) DO NOTHING")
        .bind(order_email).execute(&mut *tx).await?;
    terms::initialize(&mut tx).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&mut *tx)
        .await?;
    if seed_demo && count == 0 {
        let products = [
            (
                "Avokádový kváskový sendvič",
                "Cottage, křupavá ředkvička a pořádná porce avokáda.",
                "Slané",
                "Z naší pece",
                "180 g",
                11900_i64,
                "Celozrnný kváskový chléb, avokádo, cottage, ředkvička, rukola, citron, semínka.",
                "Lepek (pšenice, žito), mléko, sezam.",
            ),
            (
                "Jogurt, granola & lesní ovoce",
                "Bílý jogurt, naše pečená granola a šťavnaté ovoce.",
                "Sladké",
                "Ranní radost",
                "220 g",
                8900,
                "Bílý jogurt, ovesné vločky, med, mandle, maliny, borůvky.",
                "Mléko, lepek (oves), skořápkové plody (mandle).",
            ),
            (
                "Hummus bowl se zeleninou",
                "Jemný hummus, pečená cizrna a čerstvá zelenina.",
                "Bowls",
                "",
                "250 g",
                12900,
                "Cizrna, sezamová pasta tahini, olivový olej, citron, okurka, mrkev, listový salát.",
                "Sezam.",
            ),
            (
                "Banánový chlebíček",
                "Vláčný, voňavý po banánech. S vlašskými ořechy.",
                "Sladké",
                "Z naší pece",
                "100 g",
                6500,
                "Banány, pšeničná mouka, ovesný nápoj, vlašské ořechy, řepkový olej, třtinový cukr, skořice.",
                "Lepek (pšenice, oves), skořápkové plody (vlašské ořechy).",
            ),
            (
                "Celozrnný bagel s lučinou",
                "Čerstvý sýr, okurka a klíčky v měkkém bagelu.",
                "Slané",
                "Z naší pece",
                "160 g",
                9900,
                "Celozrnný pšeničný bagel, čerstvý sýr, okurka, klíčky, sezam a lněné semínko.",
                "Lepek (pšenice), mléko, sezam.",
            ),
            (
                "Pomeranč, mrkev & zázvor",
                "Svěží ovocná šťáva s malým zázvorovým probuzením.",
                "Nápoje",
                "Svěží doušek",
                "250 ml",
                6900,
                "Pomerančová šťáva, mrkvová šťáva, zázvor, citronová šťáva.",
                "Bez alergenů v ukázkové receptuře.",
            ),
        ];
        for (name, description, category, tag, weight, price, ingredients, allergens) in products {
            categories::ensure(&mut tx, category).await?;
            let id: i64 = sqlx::query_scalar("INSERT INTO products(name,description,category,tag,weight,price_cents,ingredients,allergens) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
                .bind(name).bind(description).bind(category).bind(tag).bind(weight).bind(price)
                .bind(ingredients).bind(allergens).fetch_one(&mut *tx).await?;
            sqlx::query("INSERT INTO product_prices(product_id,price_cents) VALUES ($1,$2)")
                .bind(id)
                .bind(price)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postal_codes_normalize_whitespace_and_bom_but_require_ascii_digits() {
        for input in [
            "11000",
            " 110 00 ",
            "\t11\n0\r00",
            "\u{a0}110\u{202f}00",
            "\u{feff}11\u{feff}000\u{feff}",
        ] {
            assert_eq!(normalize_postal_code(input).unwrap(), "11000");
        }
        for input in [
            "",
            "1100",
            "110000",
            "11-000",
            "11a00",
            "１１０００",
            "١١٠٠٠",
            "11\u{200b}000",
        ] {
            assert!(
                normalize_postal_code(input).is_err(),
                "accepted invalid postal code {input:?}"
            );
        }
    }

    #[test]
    fn delivery_area_normalization_preserves_default_flags_and_limits_labels() {
        let mut input: DeliveryAreaInput =
            serde_json::from_value(json!({"postal_code":"\u{feff}110 00"})).unwrap();
        input.normalize().unwrap();
        assert_eq!(input.postal_code, "11000");
        assert!(input.label.is_empty());
        assert!(input.active);
        input.label = "a".repeat(101);
        assert!(input.normalize().is_err());
    }

    #[test]
    fn delivery_skips_weekends_and_czech_holidays() {
        let window = OrderWindow::parse(1, "20:00").unwrap();
        for (now, expected) in [
            ("2026-04-02T10:00:00Z", "2026-04-07"),
            ("2026-12-23T10:00:00Z", "2026-12-28"),
            ("2026-01-03T22:59:59Z", "2026-01-05"),
            ("2026-01-03T23:00:00Z", "2026-01-05"),
        ] {
            assert_eq!(
                window.earliest(now.parse().unwrap()),
                Some(expected.parse().unwrap())
            );
        }
    }

    #[test]
    fn delivery_closes_exactly_at_configured_prague_time_in_winter_and_summer() {
        let mut input: OrderInput = serde_json::from_value(json!({
            "idempotency_key":Uuid::new_v4(), "email":"guest@example.test",
            "street":"Test 1", "city":"Praha", "postal_code":"11000",
            "delivery_date":"2026-01-05", "delivery_slot":"07:00–09:00",
            "payment_method":"cash_on_delivery", "items":[{"product_id":1,"quantity":1}],
            "expected_total_cents":100
        }))
        .unwrap();
        let slots = ["07:00–09:00".to_string()];
        for (lead_days, cutoff, date, before, closed) in [
            (
                1,
                "20:00",
                "2026-01-06",
                "2026-01-05T18:59:59Z",
                "2026-01-05T19:00:00Z",
            ),
            (
                2,
                "09:00",
                "2026-06-10",
                "2026-06-08T06:59:59Z",
                "2026-06-08T07:00:00Z",
            ),
        ] {
            let window = OrderWindow::parse(lead_days, cutoff).unwrap();
            input.delivery_date = date.parse().unwrap();
            assert!(
                input
                    .validate_delivery(&slots, &window, before.parse().unwrap())
                    .is_ok()
            );
            let now = closed.parse().unwrap();
            assert!(input.validate_delivery(&slots, &window, now).is_err());
            input.delivery_date = input.delivery_date.succ_opt().unwrap();
            assert!(input.validate_delivery(&slots, &window, now).is_ok());
        }
    }

    #[test]
    fn scheduled_windows_are_canonical_ordered_and_non_overlapping() {
        let mut windows = ["21:00-24:00", " 08:30 - 09:00 ", "09:00–12:45"].map(String::from);
        normalize_slots(&mut windows).unwrap();
        assert_eq!(windows, ["08:30–09:00", "09:00–12:45", "21:00–24:00"]);
        for invalid in [
            "24:00-24:00",
            "10:00-08:00",
            "7:00-10:10",
            "07:60-10:00",
            "🕐-🕛",
            "07:00-24:01",
        ] {
            assert!(normalize_slots(&mut [invalid.to_string()]).is_err());
        }
        assert!(normalize_slots(&mut []).is_err());
        assert!(normalize_slots(&mut ["10:00–11:00", "10:59–16:00"].map(String::from)).is_err());
    }

    #[test]
    fn shipping_threshold_is_inclusive() {
        let settings = Settings {
            delivery_fee_cents: 4900,
            free_delivery_from_cents: Some(35000),
            order_email: String::new(),
            additional_order_emails: None,
            delivery_slots: None,
            order_lead_days: Some(1),
            order_cutoff_time: Some("20:00".to_owned()),
            banquet_minimum_quantity: Some(30),
            card_on_delivery_enabled: Some(true),
            cash_on_delivery_enabled: Some(true),
            version: 1,
        };
        assert_eq!(delivery_fee(34999, &settings), 4900);
        assert_eq!(delivery_fee(35000, &settings), 0);
        assert_eq!(delivery_fee(35001, &settings), 0);
    }

    #[test]
    fn delivery_payment_and_terminal_states_are_enforced() {
        let update = |status: &str, payment: &str| OrderUpdate {
            status: status.to_owned(),
            payment_status: payment.to_owned(),
            version: 1,
        };
        assert!(
            validate_transition(
                "cash_on_delivery",
                "new",
                "unpaid",
                &update("confirmed", "unpaid")
            )
            .is_ok()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "new",
                "unpaid",
                &update("delivered", "paid")
            )
            .is_err()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "confirmed",
                "unpaid",
                &update("confirmed", "paid")
            )
            .is_err()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "out_for_delivery",
                "unpaid",
                &update("delivered", "unpaid")
            )
            .is_err()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "out_for_delivery",
                "unpaid",
                &update("delivered", "paid")
            )
            .is_ok()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "confirmed",
                "unpaid",
                &update("cancelled", "unpaid")
            )
            .is_ok()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "out_for_delivery",
                "paid",
                &update("cancelled", "unpaid")
            )
            .is_err()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "delivered",
                "paid",
                &update("cancelled", "unpaid")
            )
            .is_err()
        );
        assert!(
            validate_transition(
                "cash_on_delivery",
                "cancelled",
                "unpaid",
                &update("new", "unpaid")
            )
            .is_err()
        );
    }

    #[test]
    fn online_orders_wait_for_verified_payment_and_admin_cannot_record_it() {
        let update = |status: &str, payment: &str| OrderUpdate {
            status: status.to_owned(),
            payment_status: payment.to_owned(),
            version: 1,
        };
        assert!(
            validate_transition(
                "card",
                "awaiting_payment",
                "unpaid",
                &update("awaiting_payment", "unpaid")
            )
            .is_ok()
        );
        for status in [
            "new",
            "confirmed",
            "preparing",
            "out_for_delivery",
            "delivered",
        ] {
            for payment in ["unpaid", "paid"] {
                assert!(
                    validate_transition(
                        "card",
                        "awaiting_payment",
                        "unpaid",
                        &update(status, payment)
                    )
                    .is_err(),
                    "admin advanced unpaid online order to {status}/{payment}"
                );
            }
        }
        assert!(
            validate_transition(
                "card",
                "out_for_delivery",
                "unpaid",
                &update("delivered", "paid")
            )
            .is_err()
        );
        assert!(
            validate_transition(
                "card",
                "awaiting_payment",
                "unpaid",
                &update("awaiting_payment", "paid")
            )
            .is_err()
        );
        // Cancellation requires an additional provider-terminal check in update_order.
        assert!(
            validate_transition(
                "card",
                "awaiting_payment",
                "unpaid",
                &update("cancelled", "unpaid")
            )
            .is_ok()
        );
    }

    #[test]
    fn online_payment_stays_paid_while_order_advances() {
        for (before, after) in [
            ("new", "confirmed"),
            ("confirmed", "out_for_delivery"),
            ("out_for_delivery", "delivered"),
        ] {
            let mut update = OrderUpdate {
                status: after.to_owned(),
                payment_status: "paid".to_owned(),
                version: 1,
            };
            assert!(validate_transition("card", before, "paid", &update).is_ok());
            update.payment_status = "unpaid".to_owned();
            assert!(validate_transition("card", before, "paid", &update).is_err());
            update.status = "cancelled".to_owned();
            update.payment_status = "paid".to_owned();
            assert!(validate_transition("card", before, "paid", &update).is_err());
        }
    }

    #[test]
    fn delivery_orders_cannot_enter_online_waiting_state() {
        let update = OrderUpdate {
            status: "awaiting_payment".to_owned(),
            payment_status: "unpaid".to_owned(),
            version: 1,
        };
        for payment_method in ["cash_on_delivery", "card_on_delivery"] {
            assert!(validate_transition(payment_method, "new", "unpaid", &update).is_err());
        }
    }

    #[test]
    fn expired_online_orders_are_terminal_for_every_admin_transition() {
        for status in STATUSES {
            for payment_status in ["unpaid", "paid"] {
                let update = OrderUpdate {
                    status: status.to_owned(),
                    payment_status: payment_status.to_owned(),
                    version: 1,
                };
                assert!(
                    validate_transition("card", "expired", "unpaid", &update).is_err(),
                    "expired order changed to {status}/{payment_status}"
                );
            }
        }
        assert_eq!(status_label("expired"), "Vypršela");
    }

    #[test]
    fn only_maintenance_can_expire_an_online_order() {
        let update = OrderUpdate {
            status: "expired".to_owned(),
            payment_status: "unpaid".to_owned(),
            version: 1,
        };
        assert!(validate_transition("card", "awaiting_payment", "unpaid", &update).is_err());
        for payment_method in ["cash_on_delivery", "card_on_delivery"] {
            for before in ["new", "confirmed", "out_for_delivery"] {
                assert!(
                    validate_transition(payment_method, before, "unpaid", &update).is_err(),
                    "delivery order expired from {before}"
                );
            }
        }
    }

    #[test]
    fn duplicate_cart_items_and_invalid_addresses_are_rejected() {
        let mut input: OrderInput = serde_json::from_value(json!({"idempotency_key":Uuid::new_v4(),"email":"Guest@Example.cz ","street":"Test 1","city":"Praha","postal_code":"110 00","delivery_date":"2026-10-22","delivery_slot":"07:00–09:00","payment_method":"cash_on_delivery","items":[{"product_id":1,"quantity":2}],"expected_total_cents":23800})).unwrap();
        assert!(input.normalize().is_ok());
        assert!(input.validate_contact().is_err());
        input.name = "Jana Nová".into();
        assert!(input.validate_contact().is_err());
        input.phone = "bez čísla".into();
        assert!(input.validate_contact().is_err());
        input.phone = "+420 777 123 456".into();
        assert!(input.validate_contact().is_ok());
        assert_eq!(input.email, "guest@example.cz");
        assert_eq!(input.postal_code, "11000");
        input.payment_method = "card".to_owned();
        assert!(input.normalize().is_ok());
        input.items.push(CartItem {
            variant: None,
            product_id: 1,
            quantity: 1,
        });
        assert!(input.normalize().is_err());
        input.items.pop();
        input.postal_code = "abcde".to_owned();
        assert!(input.normalize().is_err());
    }
}
