//! Calls to Sony's mobile API, each as the account that is asking.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::http::client;
use laravel::rate_limit::{self, Limit};
use laravel::task;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use serde_json::{Value, json};

use super::store;

const API_BASE: &str = "https://m.np.playstation.com/api";
const FRIENDS_AT_ONCE: usize = 8;
/// One tool call can be many requests, and they all leave from this server.
const SONY_REQUESTS_PER_MINUTE: u32 = 150;
const SLOW_DOWN: &str = "Too many requests. Wait a minute.";
const BAD_GAME: &str = "That is not a valid npCommunicationId or trophyGroupId.";
fn reconnect() -> String {
    format!(
        "Your PlayStation login has expired. Open {}/psn and paste a new NPSSO.",
        laravel::config().app.url
    )
}

/// A reply from Sony, or a message for the person asking.
pub type Reply = laravel::Result<Result<Value, String>>;

pub async fn my_profile(account: &str) -> Reply {
    // Unlike the other user endpoints, this one won't take "me".
    get(
        account,
        |me| format!("/userProfile/v1/internal/users/{me}/profiles"),
        &[],
    )
    .await
}

pub async fn played_games(account: &str, page: Page) -> Reply {
    let query = [
        (
            "categories",
            "ps4_game,ps5_native_game,pspc_game".to_owned(),
        ),
        ("limit", page.limit(50, 200)),
        ("offset", page.offset()),
    ];
    get(
        account,
        |me| format!("/gamelist/v2/users/{me}/titles"),
        &query,
    )
    .await
}

pub async fn trophy_summary(account: &str) -> Reply {
    get(
        account,
        |me| format!("/trophy/v1/users/{me}/trophySummary"),
        &[],
    )
    .await
}

pub async fn trophy_titles(account: &str, page: Page) -> Reply {
    let query = [("limit", page.limit(50, 800)), ("offset", page.offset())];
    get(
        account,
        |me| format!("/trophy/v1/users/{me}/trophyTitles"),
        &query,
    )
    .await
}

/// Every trophy a game has, whether earned or not.
pub async fn title_trophies(account: &str, game: Game, page: Page) -> Reply {
    let Some((path, query)) = game.trophies(page) else {
        return Ok(Err(BAD_GAME.into()));
    };
    get(account, |_| format!("/trophy/v1/{path}"), &query).await
}

/// Which of a game's trophies the owner has.
pub async fn earned_trophies(account: &str, game: Game, page: Page) -> Reply {
    let Some((path, query)) = game.trophies(page) else {
        return Ok(Err(BAD_GAME.into()));
    };
    get(
        account,
        |me| format!("/trophy/v1/users/{me}/{path}"),
        &query,
    )
    .await
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct Page {
    /// Most results to return.
    pub limit: Option<u32>,
    /// How many to skip.
    pub offset: Option<u32>,
}

impl Page {
    fn limit(&self, default: u32, max: u32) -> String {
        self.limit.unwrap_or(default).clamp(1, max).to_string()
    }

    fn offset(&self) -> String {
        self.offset.unwrap_or(0).to_string()
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Game {
    /// Trophy set id such as "NPWR20188_00", from psn_get_trophy_titles.
    #[serde(rename = "npCommunicationId")]
    pub id: String,
    /// "trophy2" for PS5, "trophy" for PS4 and earlier, as psn_get_trophy_titles reports it.
    #[serde(rename = "npServiceName")]
    pub service: String,
    /// "all" (the default), "default" for the base game, or "001", "002"… for add-ons.
    #[serde(rename = "trophyGroupId")]
    pub group: Option<String>,
}

impl Game {
    /// `None` if a value could change which address is called.
    fn trophies(&self, page: Page) -> Option<(String, [(&'static str, String); 3])> {
        let group = self.group.as_deref().unwrap_or("all");
        let plain = |value: &str| {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        };
        if !plain(&self.id) || !plain(group) {
            return None;
        }
        let path = format!(
            "npCommunicationIds/{}/trophyGroups/{group}/trophies",
            self.id
        );
        let query = [
            ("npServiceName", self.service.clone()),
            ("limit", page.limit(200, 500)),
            ("offset", page.offset()),
        ];

        Some((path, query))
    }
}

/// Players whose name matches, so their account id can be found.
pub async fn search_players(account: &str, query: String, limit: Option<u32>) -> Reply {
    if !within_budget(account).await? {
        return Ok(Err(SLOW_DOWN.into()));
    }
    let Some(token) = store::access_token(account).await? else {
        return Ok(Err(reconnect()));
    };
    let limit = limit.unwrap_or(20).clamp(1, 50);
    let response = client::post(format!("{API_BASE}/search/v1/universalSearch"))
        .json(json!({
            "searchTerm": query,
            "domainRequests": [{
                "domain": "SocialAllAccounts",
                "pagination": { "cursor": "", "pageSize": limit },
            }],
        }))
        .token(token)
        .header("Accept-Language", "en-US")
        .await?;

    Ok(read(response)?.map(|body| {
        let players: Vec<&Value> = body["domainResponses"][0]["results"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|result| &result["socialMetadata"])
            .filter(|player| !player.is_null())
            .collect();
        json!(players)
    }))
}

/// The owner's friends, with their online ids.
pub async fn friends(account: &str, page: Page) -> Reply {
    // Each friend's name is a request of its own, so the pages are small.
    let query = [("limit", page.limit(20, 50)), ("offset", page.offset())];
    let mut list = match get(
        account,
        |me| format!("/userProfile/v1/internal/users/{me}/friends"),
        &query,
    )
    .await?
    {
        Ok(list) => list,
        Err(message) => return Ok(Err(message)),
    };

    let ids: Vec<String> = list["friends"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().filter(|id| is_account_id(id)))
        .map(str::to_owned)
        .collect();
    let mut friends = Vec::with_capacity(ids.len());
    for batch in ids.chunks(FRIENDS_AT_ONCE) {
        let lookups: Vec<_> = batch
            .iter()
            .map(|id| task::spawn(friend(account.to_owned(), id.clone())))
            .collect();
        for lookup in lookups {
            friends.push(lookup.await?);
        }
    }
    list["friends"] = json!(friends);

    Ok(Ok(list))
}

/// Just the id if the profile can't be read, so one friend can't spoil the list.
async fn friend(account: String, id: String) -> Value {
    let path = format!("/userProfile/v1/internal/users/{id}/profiles");
    match get(&account, |_| path, &[]).await {
        Ok(Ok(profile)) => json!({
            "accountId": id,
            "onlineId": profile["onlineId"],
            "isPlus": profile["isPlus"],
        }),
        _ => json!({ "accountId": id }),
    }
}

/// Whether someone is online and what they are playing. The owner by default.
pub async fn presence(account: &str, other: Option<String>) -> Reply {
    if other.as_deref().is_some_and(|id| !is_account_id(id)) {
        return Ok(Err(
            "`accountId` is a number, as psn_search_players gives it.".into(),
        ));
    }
    get(
        account,
        |me| {
            let id = other.as_deref().unwrap_or(me);
            format!("/userProfile/v1/internal/users/{id}/basicPresences")
        },
        &[("type", "primary".to_owned())],
    )
    .await
}

/// GET from Sony as `account`, whose id `path` is given.
async fn get(account: &str, path: impl FnOnce(&str) -> String, query: &[(&str, String)]) -> Reply {
    if !within_budget(account).await? {
        return Ok(Err(SLOW_DOWN.into()));
    }
    let Some(token) = store::access_token(account).await? else {
        return Ok(Err(reconnect()));
    };
    let response = client::get(format!("{API_BASE}{}", path(account)))
        .query(query.to_vec())
        .token(token)
        .header("Accept-Language", "en-US")
        .await?;
    read(response)
}

async fn within_budget(account: &str) -> laravel::Result<bool> {
    let limit = Limit::per_minute(SONY_REQUESTS_PER_MINUTE);
    let key = format!("sony-requests:{account}");

    Ok(rate_limit::attempt(&key, limit).await?.is_ok())
}

fn read(response: client::Response) -> Reply {
    if !response.successful() {
        let status = response.status().as_u16();
        return Ok(Err(format!("Sony answered {status}.")));
    }

    Ok(Ok(response.json()?))
}

fn is_account_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

/// The access token is a JWT, and names the account it belongs to.
pub(super) fn account_id(access_token: &str) -> Option<String> {
    let payload = access_token.split('.').nth(1)?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let id = claims["account_id"].as_str()?;

    // It goes into a URL, so nothing but digits.
    is_account_id(id).then(|| id.to_owned())
}
