use axum::{
    http::header,
    response::{Html, IntoResponse, Response},
};

const ATTRIBUTE: &str = "data-analytics-measurement-id=\"\"";
const TAG_MARKER: &str = "<!--google-tag-->";

#[derive(Clone, Copy)]
pub(crate) struct GoogleTag;

pub(crate) fn valid_measurement_id(id: &str) -> bool {
    id.strip_prefix("G-").is_some_and(|suffix| {
        (1..=62).contains(&suffix.len())
            && suffix
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    })
}

pub(crate) fn private_entry(query: Option<&str>) -> bool {
    url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()).any(|(key, _)| {
        matches!(
            key.as_ref(),
            "login_token"
                | "signin"
                | "payment_return"
                | "checkout"
                | "invite"
                | "token"
                | "invoice"
        )
    })
}

pub(crate) fn html_response(mut html: String, id: &str) -> Response {
    let tagged = valid_measurement_id(id) && html.contains(ATTRIBUTE) && html.contains(TAG_MARKER);
    if tagged {
        let scripts = format!(
            "<script src=\"/analytics/initialize.js\"></script>\n<script async referrerpolicy=\"no-referrer\" src=\"https://www.googletagmanager.com/gtag/js?id={id}\"></script>"
        );
        html = html
            .replacen(
                ATTRIBUTE,
                &format!("data-analytics-measurement-id=\"{id}\""),
                1,
            )
            .replacen(TAG_MARKER, &scripts, 1);
    }
    let mut response = ([(header::CACHE_CONTROL, "no-cache")], Html(html)).into_response();
    if tagged {
        response.extensions_mut().insert(GoogleTag);
    }
    response
}
