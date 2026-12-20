//! One photo position per product, shared by its card, detail and full-screen view.
use super::{Icon, Product, Shop, close_dialog, open_dialog, ordinary_link_click, product_image};
use leptos::{ev, prelude::*, wasm_bindgen::JsCast};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Surface {
    Card,
    Detail,
    Viewer,
}

fn step(shop: Shop, id: i64, count: usize, forward: bool) {
    if count > 1 {
        shop.photos.update(|photos| {
            let index = photos.entry(id).or_default();
            *index = (*index + if forward { 1 } else { count - 1 }) % count;
        });
    }
}

pub(super) fn navigate(shop: Shop, id: i64, event: ev::KeyboardEvent) {
    if event.alt_key()
        || event.ctrl_key()
        || event.meta_key()
        || event.shift_key()
        || event.default_prevented()
        || matches!(
            event_target::<web_sys::Element>(&event).tag_name().as_str(),
            "INPUT" | "SELECT" | "TEXTAREA"
        )
    {
        return;
    }
    let forward = match event.key().as_str() {
        "ArrowRight" => true,
        "ArrowLeft" => false,
        _ => return,
    };
    let count = shop.products.with_untracked(|items| {
        items
            .iter()
            .find(|p| p.id == id)
            .map_or(0, |p| p.photo_paths().count())
    });
    if count > 1 {
        event.prevent_default();
        step(shop, id, count, forward);
    }
}

pub(super) fn gallery(product: &Product, shop: Shop, surface: Surface) -> impl IntoView + use<> {
    let id = product.id;
    let photos: Vec<_> = product.photo_paths().map(str::to_owned).collect();
    let count = photos.len();
    let selected = Memo::new(move |_| {
        shop.photos.with(|map| {
            map.get(&id)
                .copied()
                .unwrap_or(0)
                .min(count.saturating_sub(1))
        })
    });
    let markers = (count > 1).then(|| {
        let detail = surface == Surface::Detail;
        let buttons = photos.iter().enumerate().map(|(index, path)| {
            view! {
                <button type="button" aria-label=format!("Zobrazit fotografii {} z {count}", index + 1)
                    aria-pressed=move || (selected.get() == index).to_string()
                    on:click=move |_| shop.photos.update(|map| { map.insert(id, index); })>
                    {detail.then(|| view! {<img src=path.clone() width="64" height="64" alt="" loading="lazy" decoding="async"/>})}
                </button>
            }
        }).collect_view();
        view! {
            <div class=if detail {"product-gallery-thumbnails"} else {"gallery-dots"}
                role="group" aria-label="Výběr fotografie">{buttons}</div>
        }
    });
    let name = product.name.clone();
    let image = if count == 0 {
        product_image(product).into_any()
    } else {
        view! {
            <img class="catalog-photo" draggable="false" loading=if surface == Surface::Card {"lazy"} else {"eager"}
                decoding="async" src=move || photos[selected.get()].clone()
                alt=move || if count == 1 {name.clone()} else {format!("{name}, fotografie {} z {count}", selected.get() + 1)}/>
        }.into_any()
    };

    // Capture on the link/button itself so a drag ending outside still suppresses its click.
    let origin = StoredValue::new(None::<(i32, i32, i32)>);
    let dragged = StoredValue::new(false);
    let start = move |ev: ev::PointerEvent| {
        if !ev.is_primary() || ev.button() != 0 {
            return;
        }
        dragged.set_value(false);
        if let Some(target) = ev
            .current_target()
            .and_then(|el| el.dyn_into::<web_sys::Element>().ok())
        {
            let _ = target.set_pointer_capture(ev.pointer_id());
        }
        origin.set_value(Some((ev.pointer_id(), ev.client_x(), ev.client_y())));
    };
    let track = move |ev: ev::PointerEvent| {
        if let Some((pointer, x, y)) = origin.get_value()
            && pointer == ev.pointer_id()
            && (ev.client_x() - x).abs().max((ev.client_y() - y).abs()) > 7
        {
            dragged.set_value(true);
        }
    };
    let finish = move |ev: ev::PointerEvent| {
        let Some((pointer, x, y)) = origin.get_value() else {
            return;
        };
        if pointer != ev.pointer_id() {
            return;
        }
        origin.set_value(None);
        let dx = ev.client_x() - x;
        let dy = ev.client_y() - y;
        if dx.abs().max(dy.abs()) > 7 {
            dragged.set_value(true);
        }
        if dx.abs() >= 32 && dx.abs() > dy.abs() {
            step(shop, id, count, dx < 0);
        }
    };
    let cancel = move |_| origin.set_value(None);
    let zoom = move || {
        shop.zoom_product.set(id);
        open_dialog(shop.photo_viewer);
    };
    let activate = move |ev: ev::MouseEvent| {
        if ev.detail() != 0 && dragged.get_value() {
            ev.prevent_default();
            return;
        }
        if surface == Surface::Card {
            if ordinary_link_click(&ev) {
                ev.prevent_default();
                shop.open_product(id);
            }
        } else if surface == Surface::Viewer {
            close_dialog(shop.photo_viewer);
        } else {
            zoom();
        }
    };
    let zoom_label = format!("Zvětšit fotografii: {}", product.name);
    let frame = if surface == Surface::Card {
        view! {
            <a class="product-photo photo-frame" href=format!("/?product={id}") draggable="false"
                aria-label=format!("Podrobnosti: {}", product.name)
                on:pointerdown=start on:pointermove=track on:pointerup=finish on:pointercancel=cancel on:click=activate>
                {image}
            </a>
            {(product.banquet || !product.tag.trim().is_empty()).then(|| view! {
                <div class="product-tag product-meta">
                    {product.banquet.then(||view! {<span class="product-banquet">"Banketní pečivo"</span>})}
                    {(!product.tag.trim().is_empty()).then(|| view! {<span>{product.tag.clone()}</span>})}
                </div>
            })}
            {(count > 0).then(|| view! {
                <button class="gallery-zoom" type="button" aria-label=zoom_label on:click=move |_| zoom()><Icon name="zoom"/></button>
            })}
        }.into_any()
    } else if count == 0 {
        view! {<div class="detail-photo photo-frame" role="img" aria-label=product.name.clone()>{image}</div>}.into_any()
    } else {
        view! {
            <button type="button" class="detail-photo photo-frame"
                aria-label=if surface == Surface::Viewer {"Zavřít zvětšenou fotografii".to_owned()} else {zoom_label}
                on:pointerdown=start on:pointermove=track on:pointerup=finish on:pointercancel=cancel on:click=activate>
                {image}
                {(surface == Surface::Detail).then(|| view! {<span class="gallery-zoom"><Icon name="zoom"/></span>})}
            </button>
        }.into_any()
    };
    view! {
        <div class="product-gallery" class:multiple-photos=(count > 1) role="group"
            aria-label=format!("Fotografie produktu {}", product.name)
            on:keydown=move |ev| if surface == Surface::Card {navigate(shop, id, ev)}>
            <div class="gallery-stage">
                {frame}
                {(count > 1).then(|| view! {
                    <button class="gallery-prev" type="button" aria-label="Předchozí fotografie"
                        on:click=move |_| step(shop, id, count, false)><Icon name="back"/></button>
                    <button class="gallery-next" type="button" aria-label="Další fotografie"
                        on:click=move |_| step(shop, id, count, true)><Icon/></button>
                    <span class="sr-only" aria-live="polite" aria-atomic="true">{move || format!("Fotografie {} z {count}", selected.get() + 1)}</span>
                })}
            </div>
            {markers}
        </div>
    }
}

#[component]
pub(super) fn PhotoViewer(shop: Shop) -> impl IntoView {
    view! {
        <dialog class="photo-viewer" node_ref=shop.photo_viewer aria-label="Zvětšená fotografie produktu"
            on:keydown=move |event| navigate(shop, shop.zoom_product.get_untracked(), event)
            on:close=move |_| {
                if !shop.photo_viewer.get_untracked().is_some_and(|viewer| viewer.open()) {
                    shop.zoom_product.set(0);
                }
            }>
            <button class="icon-button floating-close" type="button" aria-label="Zavřít zvětšení"
                on:click=move |_| close_dialog(shop.photo_viewer)><Icon name="close"/></button>
            {move || {
                let id = shop.zoom_product.get();
                shop.products.with(|items| items.iter().find(|p| p.id == id).map(|p| gallery(p, shop, Surface::Viewer)))
            }}
        </dialog>
    }
}
