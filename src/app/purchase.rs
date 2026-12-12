use crate::catalog::{Order, PaymentResponse};

#[cfg(target_arch = "wasm32")]
use super::{cart_storage::has_consent, saved_payment_recovery, storage_get, storage_set};

#[cfg(any(test, target_arch = "wasm32"))]
fn payload(order: &Order, payment: Option<&PaymentResponse>) -> Option<serde_json::Value> {
    let (status, payment_status) = match (order.payment_method.as_str(), payment) {
        ("cash_on_delivery" | "card_on_delivery", None) => (&order.status, &order.payment_status),
        ("card", Some(p))
            if p.environment == "production"
                && p.payment_state == "paid"
                && p.payment_status == "paid" =>
        {
            (&p.status, &p.payment_status)
        }
        _ => return None,
    };
    if !matches!(
        status.as_str(),
        "new" | "confirmed" | "out_for_delivery" | "delivered"
    ) || !matches!(payment_status.as_str(), "unpaid" | "paid")
        || order.number.is_empty()
        || order.number.starts_with("TEST-")
        || order.items.is_empty()
    {
        return None;
    }

    // Both amounts and item descriptions come from the accepted order snapshot.
    // Customer fields and payment capabilities must never enter the event.
    let items = order
        .items
        .iter()
        .map(|line| {
            let mut item = serde_json::json!({
                "item_id": line.product_id.to_string(), "item_name": line.name,
                "price": line.unit_price_cents as f64 / 100.0, "quantity": line.quantity,
            });
            if let Some(variant) = &line.variant {
                item["item_variant"] = serde_json::json!(variant);
            }
            item
        })
        .collect::<Vec<_>>();
    Some(serde_json::json!({
        "transaction_id": order.number, "currency": "CZK",
        "value": order.subtotal_cents as f64 / 100.0,
        "shipping": order.delivery_fee_cents as f64 / 100.0, "items": items,
    }))
}

pub(super) fn dispatch(order: &Order, payment: Option<&PaymentResponse>) {
    #[cfg(target_arch = "wasm32")]
    {
        if !has_consent() {
            return;
        }
        let (Some(window), Some(payload)) = (web_sys::window(), payload(order, payment)) else {
            return;
        };
        let Ok(detail) = js_sys::JSON::parse(&payload.to_string()) else {
            return;
        };
        let init = web_sys::CustomEventInit::new();
        init.set_detail(&detail);
        if let Ok(event) = web_sys::CustomEvent::new_with_event_init_dict("brunch:purchase", &init)
        {
            let _ = window.dispatch_event(&event);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (order, payment);
}

#[cfg(target_arch = "wasm32")]
const RETURN: &str = "brunch-payment-resume";

// Keep the raw gateway return entirely tag-free. Only the exact return for
// this tab's checkout can reopen its existing recovery on a fresh public page.
pub(super) fn redirect_gateway_return() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return false;
        };
        let location = window.location();
        if location.pathname().as_deref() != Ok("/") || location.hash().as_deref() != Ok("") {
            return false;
        }
        let Ok(query) = location.search() else {
            return false;
        };
        let Some(id) = query.strip_prefix("?payment_return=") else {
            return false;
        };
        if !has_consent() {
            return false;
        }
        // Older checkouts omitted the flag. Current consent still gates the
        // handoff, and the clean response supplies the current tag settings.
        if !saved_payment_recovery(Some(id)).is_some_and(|r| {
            r.order.id == id
                && r.order.payment_method == "card"
                && !r.order.is_test_payment()
                && r.payment_environment.as_deref() != Some("staging")
                && r.resume_on_public_page != Some(false)
        }) || !storage_set(RETURN, Some(id), true)
        {
            return false;
        }
        if location.replace("/").is_ok() {
            return true;
        }
        storage_set(RETURN, None, true);
    }
    false
}

pub(super) fn take_clean_return() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let id = storage_get(RETURN, true)?;
        let location = web_sys::window()?.location();
        (storage_set(RETURN, None, true)
            && location.pathname().ok()? == "/"
            && location.search().ok()?.is_empty()
            && location.hash().ok()?.is_empty())
        .then_some(id)
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn order() -> Order {
        serde_json::from_value(json!({
            "id": "internal-id", "number": "BR-00000001", "payment_method": "cash_on_delivery",
            "status": "new", "payment_status": "unpaid", "email": "private@example.test",
            "notes": "private note", "subtotal_cents": 2450, "delivery_fee_cents": 4900, "total_cents": 7350,
            "items": [{"product_id": 13, "name": "Koláč (Mák)", "variant": "Mák",
                "unit_price_cents": 1225, "quantity": 2, "total_cents": 2450}]
        })).unwrap()
    }

    #[test]
    fn purchase_contains_only_order_number_merchandise_and_shipping() {
        let mut order = order();
        let expected = json!({"transaction_id":"BR-00000001","currency":"CZK","value":24.5,"shipping":49.0,
            "items":[{"item_id":"13","item_name":"Koláč (Mák)","item_variant":"Mák","price":12.25,"quantity":2}]});
        for method in ["cash_on_delivery", "card_on_delivery"] {
            order.payment_method = method.into();
            assert_eq!(payload(&order, None), Some(expected.clone()));
        }
        order.status = "cancelled".into();
        assert!(payload(&order, None).is_none());
    }

    #[test]
    fn purchase_requires_verified_production_online_payment_in_an_accepted_order() {
        let mut order = order();
        order.payment_method = "card".into();
        order.status = "awaiting_payment".into();
        assert!(payload(&order, None).is_none());
        for (env, gateway, state, payment, accepted) in [
            ("production", "paid", "new", "paid", true),
            ("production", "pending", "awaiting_payment", "unpaid", false),
            ("production", "review", "expired", "paid", false),
            ("production", "paid", "cancelled", "refunded", false),
            ("staging", "paid", "new", "paid", false),
        ] {
            let status = serde_json::from_value(json!({
                "environment": env, "payment_state": gateway, "status": state, "payment_status": payment,
            })).unwrap();
            assert_eq!(payload(&order, Some(&status)).is_some(), accepted);
            order.number = "TEST-BR-00000001".into();
            assert!(payload(&order, Some(&status)).is_none());
            order.number = "BR-00000001".into();
        }
    }
}
