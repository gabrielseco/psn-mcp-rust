//! The page where the owner lets a client in. This is the only step a person sees.

use laravel::axum::Form;
use laravel::axum::extract::Query;
use laravel::axum::http::StatusCode;
use laravel::axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use url::Url;

use super::client::{self, Client};
use super::grant::{self, CodeGrant};
use super::{MCP_PATH, app_url};
use crate::psn::page::npsso;
use crate::psn::store;
use crate::web::{self, NPSSO_FIELD, escape};

/// The OAuth parameters, sent in the query first and then as hidden form fields.
#[derive(Deserialize)]
pub struct Authorization {
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    code_challenge: String,
    #[serde(default)]
    code_challenge_method: String,
    state: Option<String>,
    resource: Option<String>,
}

#[derive(Deserialize)]
pub struct Approval {
    #[serde(flatten)]
    authorization: Authorization,
    #[serde(default)]
    npsso: String,
}

pub async fn show(Query(request): Query<Authorization>) -> laravel::Result<Response> {
    Ok(match check(&request).await? {
        Ok(client) => consent_page(StatusCode::OK, &client, &request, None),
        Err(response) => response,
    })
}

pub async fn approve(Form(approval): Form<Approval>) -> laravel::Result<Response> {
    let request = approval.authorization;
    let client = match check(&request).await? {
        Ok(client) => client,
        Err(response) => return Ok(response),
    };

    // The NPSSO says whose data this client is being given.
    let account_id = match store::connect(npsso(&approval.npsso)).await? {
        Ok(account_id) => account_id,
        Err(refusal) => {
            let error = Some(refusal.message());
            return Ok(consent_page(refusal.status(), &client, &request, error));
        }
    };

    client::mark_approved(&request.client_id).await?;

    let code = grant::create_code(&CodeGrant {
        client_id: request.client_id.clone(),
        account_id,
        redirect_uri: request.redirect_uri.clone(),
        code_challenge: request.code_challenge.clone(),
    })
    .await?;

    Ok(redirect_back(&request, ("code", &code)))
}

/// Validate a request. `Err` is the response to send instead of carrying on.
async fn check(request: &Authorization) -> laravel::Result<Result<Client, Response>> {
    // Until the client and its URI are known good, never redirect: that would
    // send people wherever a link's author likes.
    let client = client::find(&request.client_id).await?;
    let Some(client) = client.filter(|c| {
        c.redirect_uris.contains(&request.redirect_uri)
            && client::allows_redirect(&request.redirect_uri)
    }) else {
        return Ok(Err(web::page(
            StatusCode::BAD_REQUEST,
            "Link not valid",
            "<h1>This link doesn't work</h1><p>Unknown client or redirect address.</p>",
        )));
    };

    let resource_ok = request
        .resource
        .as_ref()
        .is_none_or(|resource| *resource == app_url(MCP_PATH));
    let error = if request.response_type != "code" {
        Some("unsupported_response_type")
    } else if request.code_challenge.is_empty() || request.code_challenge_method != "S256" {
        Some("invalid_request")
    } else if !resource_ok {
        Some("invalid_target")
    } else {
        None
    };

    Ok(match error {
        Some(error) => Err(redirect_back(request, ("error", error))),
        None => Ok(client),
    })
}

fn redirect_back(request: &Authorization, (key, value): (&str, &str)) -> Response {
    let mut url = Url::parse(&request.redirect_uri).expect("registration checked it");
    url.query_pairs_mut().append_pair(key, value);
    if let Some(state) = &request.state {
        url.query_pairs_mut().append_pair("state", state);
    }
    Redirect::to(url.as_str()).into_response()
}

fn consent_page(
    status: StatusCode,
    client: &Client,
    request: &Authorization,
    error: Option<&str>,
) -> Response {
    // Anyone can register under any name, so show where the access really goes.
    let name = escape(client.name.as_deref().unwrap_or("An unnamed client"));
    // Parsed, so a lookalike host saved before ASCII was required shows as `xn--`.
    let url = Url::parse(&request.redirect_uri).expect("registration checked it");
    let host = escape(url.host_str().unwrap_or_default());
    let destination = escape(url.as_str());
    let error = web::alert(error);
    let hidden: String = [
        ("client_id", Some(&request.client_id)),
        ("redirect_uri", Some(&request.redirect_uri)),
        ("response_type", Some(&request.response_type)),
        ("code_challenge", Some(&request.code_challenge)),
        (
            "code_challenge_method",
            Some(&request.code_challenge_method),
        ),
        ("state", request.state.as_ref()),
        ("resource", request.resource.as_ref()),
    ]
    .into_iter()
    .filter_map(|(key, value)| {
        let value = escape(value?);
        Some(format!(
            "<input type=\"hidden\" name=\"{key}\" value=\"{value}\">"
        ))
    })
    .collect();

    web::page(
        status,
        "Allow access",
        &format!(
            "<h1>Connect {name} to your PlayStation?</h1>\
             <p>It will be able to read your profile, games, trophies and friends. \
             Access goes to <strong class=\"host\">{host}</strong>\
             <code>{destination}</code></p>\
             <p><strong>Only continue if you just started this yourself.</strong></p>{error}\
             <form method=\"post\" action=\"/oauth/authorize\">{hidden}{NPSSO_FIELD}\
             <button>Allow access</button></form>"
        ),
    )
}
