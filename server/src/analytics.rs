use axum::{
    http::header,
    response::{Html, IntoResponse, Response},
};

const ATTRIBUTE: &str = "data-analytics-measurement-id=\"\"";
const TAG_MARKER: &str = "<!--google-tag-->";

#[derive(Clone, Copy)]
pub(crate) enum GoogleTag {
    Analytics,
    TagManager,
}

impl GoogleTag {
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        let (prefix, suffix) = id.split_once('-')?;
        let tag = match prefix {
            "G" => Self::Analytics,
            "GTM" => Self::TagManager,
            _ => return None,
        };
        ((1..=62).contains(&suffix.len())
            && suffix
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        .then_some(tag)
    }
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
    let tag =
        GoogleTag::from_id(id).filter(|_| html.contains(ATTRIBUTE) && html.contains(TAG_MARKER));
    if let Some(tag) = tag {
        // A GTM container can run custom tags. The client loads it after analytics consent.
        let mut scripts = String::from("<script src=\"/analytics/initialize.js\"></script>");
        if matches!(tag, GoogleTag::Analytics) {
            scripts.push_str(&format!("\n<script async referrerpolicy=\"no-referrer\" src=\"https://www.googletagmanager.com/gtag/js?id={id}\"></script>"));
        }
        html = html
            .replacen(
                ATTRIBUTE,
                &format!("data-analytics-measurement-id=\"{id}\""),
                1,
            )
            .replacen(TAG_MARKER, &scripts, 1);
    }
    let mut response = ([(header::CACHE_CONTROL, "no-cache")], Html(html)).into_response();
    if let Some(tag) = tag {
        response.extensions_mut().insert(tag);
    }
    response
}
