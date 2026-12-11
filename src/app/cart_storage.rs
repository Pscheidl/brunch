use super::{Cart, Shop, catalog, now_millis, storage_get, storage_set};
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const CART: &str = "brunch-cart-v2";
const VARIANTS: &str = "brunch-variants";
const CHOICE: &str = "brunch-remember-cart-until";
const SAVED: &str = "brunch-remembered-basket";
const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Serialize, Deserialize)]
struct SavedBasket {
    until: i64,
    cart: Cart,
    variants: BTreeMap<i64, String>,
}

// A negative expiry remembers a refusal without retaining the goods.
fn choice() -> Option<i64> {
    let raw = storage_get(CHOICE, false)?;
    let now = now_millis() as u64;
    let until = raw.parse::<i64>().ok().filter(|value| {
        let expires = value.unsigned_abs();
        expires > now && expires <= now + WEEK_MS as u64
    });
    if until.is_none() {
        storage_set(CHOICE, None, false);
        storage_set(SAVED, None, false);
    }
    until
}

fn save_session_map(key: &str, values: &BTreeMap<i64, impl Serialize>) -> bool {
    let json = if values.is_empty() {
        None
    } else {
        serde_json::to_string(values).ok()
    };
    if storage_get(key, true) == json {
        return false;
    }
    storage_set(key, json.as_deref(), true);
    true
}

impl Shop {
    #[cfg(target_arch = "wasm32")]
    pub(super) fn refresh_remember_cart(self) {
        let value = choice().map(|until| until > 0);
        if self.remember_cart.get_untracked() != value {
            self.remember_cart.set(value);
        }
    }

    pub(super) fn restore_cart(self) {
        let until = choice();
        self.remember_cart.set(until.map(|until| until > 0));
        let saved = until.filter(|until| *until > 0).and_then(|until| {
            serde_json::from_str::<SavedBasket>(&storage_get(SAVED, false)?)
                .ok()
                .filter(|saved| saved.until == until)
        });
        if saved.is_none() {
            storage_set(SAVED, None, false);
        }
        // Move carts created by the previous storefront into this tab once.
        // A legacy cart is never evidence that its owner asked to remember it.
        let session_cart = storage_get(CART, true).or_else(|| storage_get(CART, false));
        let session_variants = storage_get(VARIANTS, true).or_else(|| storage_get(VARIANTS, false));
        // While recovering a checkout its basket must still match its draft.
        // Otherwise an opted-in tab reopens the latest shared basket, even
        // if it was emptied by a purchase in a different tab.
        let (cart, variants) = if until.is_some_and(|until| until > 0) && !self.pending_attempt() {
            saved
                .map(|basket| (basket.cart, basket.variants))
                .unwrap_or_default()
        } else {
            (
                session_cart
                    .map(|raw| catalog::parse_cart(&raw))
                    .unwrap_or_default(),
                session_variants
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or_default(),
            )
        };
        save_session_map(CART, &cart);
        save_session_map(VARIANTS, &variants);
        self.cart.set(cart);
        self.variants.set(variants);
        storage_set(CART, None, false);
        storage_set(VARIANTS, None, false);
    }

    pub(super) fn set_remember_cart(self, remember: bool) {
        let expires = now_millis() as i64 + WEEK_MS;
        let value = if remember { expires } else { -expires };
        if !storage_set(CHOICE, Some(&value.to_string()), false) {
            self.cart_storage_failed(remember);
            return;
        }
        self.remember_cart.set(Some(remember));
        if remember {
            self.save_remembered_cart(
                expires,
                self.cart.get_untracked(),
                self.variants.get_untracked(),
            );
        } else {
            storage_set(SAVED, None, false);
        }
    }

    pub(super) fn save_cart(self) {
        let cart = self.cart.get();
        let variants = self.variants.get();
        let cart_changed = save_session_map(CART, &cart);
        let variants_changed = save_session_map(VARIANTS, &variants);
        // The live local choice is authoritative even in a tab that has not
        // received the other tab's storage event yet.
        if (cart_changed || variants_changed)
            && self.remember_cart.get_untracked() == Some(true)
            && let Some(until) = choice().filter(|until| *until > 0)
        {
            self.save_remembered_cart(until, cart, variants);
        }
    }

    fn save_remembered_cart(self, until: i64, cart: Cart, mut variants: BTreeMap<i64, String>) {
        if cart.is_empty() {
            storage_set(SAVED, None, false);
            return;
        }
        variants.retain(|id, _| cart.contains_key(id));
        let snapshot = SavedBasket {
            until,
            cart,
            variants,
        };
        let value = serde_json::to_string(&snapshot).expect("product IDs and quantities serialize");
        let written = storage_set(SAVED, Some(&value), false);
        if choice() != Some(until) {
            if written && storage_get(SAVED, false).as_ref() == Some(&value) {
                storage_set(SAVED, None, false);
            }
        } else if !written {
            self.cart_storage_failed(true);
        }
    }

    fn cart_storage_failed(self, notify: bool) {
        storage_set(CHOICE, None, false);
        storage_set(SAVED, None, false);
        self.remember_cart.set(Some(false));
        if notify {
            self.notice
                .set("Prohlížeč neumožňuje uložit košík pro příští návštěvu.".into());
        }
    }
}
