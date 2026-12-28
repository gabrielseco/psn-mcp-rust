//! `/psn`: reconnect an expired PlayStation login, or delete the account. The
//! NPSSO is the proof of who is asking, so there is nothing else to sign in to.

use laravel::axum::Form;
use laravel::axum::http::StatusCode;
use laravel::axum::response::Response;
use serde::Deserialize;

use super::store;
use crate::web::{self, NPSSO_FIELD};

#[derive(Deserialize)]
pub struct Submission {
    #[serde(default)]
    npsso: String,
}

pub async fn show() -> Response {
    form(StatusCode::OK, None)
}

pub async fn connect(Form(input): Form<Submission>) -> laravel::Result<Response> {
    if let Err(refusal) = store::connect(npsso(&input.npsso)).await? {
        return Ok(form(refusal.status(), Some(refusal.message())));
    }

    Ok(done(
        "Reconnected",
        "Your PlayStation login is renewed. You can close this page.",
    ))
}

pub async fn delete(Form(input): Form<Submission>) -> laravel::Result<Response> {
    if let Err(refusal) = store::delete(npsso(&input.npsso)).await? {
        return Ok(form(refusal.status(), Some(refusal.message())));
    }

    Ok(done(
        "Deleted",
        "Everything stored for your account is gone, and apps you approved are cut off.",
    ))
}

/// The value alone, or the whole `{"npsso":"…"}` that Sony's page shows.
pub(crate) fn npsso(pasted: &str) -> &str {
    let pasted = pasted.trim();

    pasted
        .strip_prefix(r#"{"npsso":""#)
        .and_then(|rest| rest.strip_suffix(r#""}"#))
        .unwrap_or(pasted)
}

fn done(title: &str, message: &str) -> Response {
    web::page(
        StatusCode::OK,
        title,
        &format!("<h1>{title}</h1><p>{message}</p>"),
    )
}

fn form(status: StatusCode, error: Option<&str>) -> Response {
    let error = web::alert(error);
    // The second form needs its own id for the field.
    let delete_field = NPSSO_FIELD
        .split_once("<label")
        .map(|(_, field)| format!("<label{field}").replace("\"npsso\">", "\"delete-npsso\">"))
        .unwrap_or_default()
        .replace("id=\"npsso\"", "id=\"delete-npsso\"");

    web::page(
        status,
        "Your account",
        &format!(
            "<h1>Reconnect PlayStation</h1><p>For when your login has expired.</p>{error}\
             <form method=\"post\" action=\"/psn\">{NPSSO_FIELD}<button>Reconnect</button></form>\
             <h2>Delete your account</h2><p>Removes your stored tokens and cuts off every app \
             you approved. Paste an NPSSO to show the account is yours.</p>\
             <form method=\"post\" action=\"/psn/delete\">{delete_field}\
             <button class=\"quiet\">Delete everything</button></form>"
        ),
    )
}
