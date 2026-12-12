use super::{Cart, Shop, catalog, now_millis, storage_get, storage_set};
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const CART: &str = "brunch-cart-v2";
const VARIANTS: &str = "brunch-variants";
const CONSENT: &str = "brunch-cookie-consent-v1";
const LEGACY_CHOICE: &str = "brunch-remember-cart-until";
const SAVED: &str = "brunch-remembered-basket";
// Once this tab uses the shared basket, an empty shared basket also wins on reload.
const SHARED_IN_TAB: &str = "brunch-cart-shared";
const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Serialize, Deserialize)]
struct SavedBasket {
    until: i64,
    cart: Cart,
    variants: BTreeMap<i64, String>,
}

pub(super) fn has_consent() -> bool {
    storage_get(CONSENT, false).as_deref() == Some("granted")
}

fn read_basket() -> Option<SavedBasket> {
    let saved: SavedBasket = serde_json::from_str(&storage_get(SAVED, false)?).ok()?;
    let now = now_millis() as i64;
    (saved.until > now && saved.until <= now + WEEK_MS).then_some(saved)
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
    pub(super) fn restore_cart(self) {
        let consent = storage_get(CONSENT, false);
        let granted = consent.as_deref() == Some("granted");
        let legacy = storage_get(LEGACY_CHOICE, false);
        let saved = read_basket().filter(|snapshot| {
            legacy
                .as_deref()
                .is_none_or(|value| value.parse::<i64>() == Ok(snapshot.until))
        });

        let tab_cart = storage_get(CART, true).or_else(|| storage_get(CART, false));
        let tab_variants = storage_get(VARIANTS, true).or_else(|| storage_get(VARIANTS, false));
        let was_shared = storage_get(SHARED_IN_TAB, true).is_some();
        let pending = self.pending_attempt();
        // Keep a valid old basket in this tab on upgrade. Its old permission
        // does not grant consent for this browser or any other feature.
        let migrate_legacy = consent.is_none() && legacy.is_some() && tab_cart.is_none();
        let valid_saved = saved.is_some();
        let use_shared = !pending && (granted || migrate_legacy) && valid_saved;
        let (cart, variants) = if let Some(snapshot) = saved.filter(|_| use_shared) {
            (snapshot.cart, snapshot.variants)
        } else if granted && was_shared && !pending {
            // Another tab emptied the shared basket, or its seven days elapsed.
            (Cart::new(), BTreeMap::new())
        } else {
            (
                tab_cart
                    .map(|raw| catalog::parse_cart(&raw))
                    .unwrap_or_default(),
                tab_variants
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or_default(),
            )
        };
        storage_set(LEGACY_CHOICE, None, false);
        storage_set(CART, None, false);
        storage_set(VARIANTS, None, false);
        if !granted || !valid_saved {
            storage_set(SAVED, None, false);
        }
        save_session_map(CART, &cart);
        save_session_map(VARIANTS, &variants);
        storage_set(SHARED_IN_TAB, (granted && use_shared).then_some("1"), true);
        self.cart.set(cart);
        self.variants.set(variants);
        if granted && !use_shared && !pending {
            self.apply_cart_consent();
        }
    }

    pub(super) fn apply_cart_consent(self) {
        if !has_consent() {
            storage_set(SAVED, None, false);
            storage_set(SHARED_IN_TAB, None, true);
        } else if storage_get(SHARED_IN_TAB, true).is_none()
            && !self.cart.get_untracked().is_empty()
        {
            self.save_remembered_cart(self.cart.get_untracked(), self.variants.get_untracked());
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn sync_cart_consent(self, key: Option<&str>) {
        if key.is_some_and(|key| key != CONSENT) {
            return;
        }
        // Consent can be given in a different tab, including on the terms page.
        // Adopt an existing shared basket on next reload instead of overwriting it.
        if has_consent() && read_basket().is_some() {
            storage_set(SHARED_IN_TAB, Some("1"), true);
        } else {
            self.apply_cart_consent();
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn prune_remembered_cart(self) {
        if !has_consent() {
            storage_set(SAVED, None, false);
            storage_set(SHARED_IN_TAB, None, true);
        } else if read_basket().is_none() {
            storage_set(SAVED, None, false);
        }
    }

    pub(super) fn save_cart(self) {
        let cart = self.cart.get();
        let variants = self.variants.get();
        let cart_changed = save_session_map(CART, &cart);
        let variants_changed = save_session_map(VARIANTS, &variants);
        if (cart_changed || variants_changed) && has_consent() {
            self.save_remembered_cart(cart, variants);
        }
    }

    fn save_remembered_cart(self, cart: Cart, mut variants: BTreeMap<i64, String>) {
        if cart.is_empty() {
            storage_set(SAVED, None, false);
            storage_set(SHARED_IN_TAB, None, true);
            return;
        }
        variants.retain(|id, _| cart.contains_key(id));
        let snapshot = SavedBasket {
            until: now_millis() as i64 + WEEK_MS,
            cart,
            variants,
        };
        let value = serde_json::to_string(&snapshot).expect("product IDs and quantities serialize");
        if !storage_set(SAVED, Some(&value), false) {
            storage_set(SAVED, None, false);
            storage_set(SHARED_IN_TAB, None, true);
            self.notice
                .set("Prohlížeč neumožňuje uložit košík pro příští návštěvu.".into());
        } else if has_consent() {
            storage_set(SHARED_IN_TAB, Some("1"), true);
        } else if storage_get(SAVED, false).as_ref() == Some(&value) {
            storage_set(SAVED, None, false);
            storage_set(SHARED_IN_TAB, None, true);
        }
    }
}
