//! The MCP endpoint. `oauth::guard::require_token` guards its route and says
//! whose data the request may see.

use laravel::axum::body::Body;
use laravel::axum::extract::Request;
use laravel::axum::http::StatusCode;
use laravel::axum::response::{IntoResponse, Response};
use laravel::context::Context;
use laravel::rate_limit::{self, Limit};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::schemars::{self, JsonSchema};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::Deserialize;
use tower::ServiceExt;
use url::Url;

use crate::oauth::guard::Account;
use crate::psn::api::{self, Game, Page};

/// Per account, so one can't use up what Sony allows this server.
const CALLS_PER_MINUTE: u32 = 60;
const ISSUES: &str = "https://github.com/gabrielseco/psn-mcp-rust/issues/new";

#[derive(Clone)]
struct PsnServer {
    /// rmcp runs tools in tasks of its own, which would lose the application:
    /// config, database and HTTP client. This carries it over.
    context: Context,
    /// Whose data the tools read.
    account: String,
}

#[tool_router]
impl PsnServer {
    #[tool(
        title = "Ping",
        annotations(read_only_hint = true),
        description = "Check that the server is reachable"
    )]
    fn ping(&self) -> String {
        "pong".into()
    }

    #[tool(
        title = "Get your profile",
        annotations(read_only_hint = true),
        description = "Get your PlayStation Network profile: online id, about-me, avatars, \
                          languages, and PS Plus and verification status"
    )]
    async fn psn_get_profile(&self) -> ToolReply {
        self.run(api::my_profile(&self.account)).await
    }

    #[tool(
        title = "List played games",
        annotations(read_only_hint = true),
        description = "List the PS4 and PS5 games you have played, with play counts, first \
                          and last played dates and total play time"
    )]
    async fn psn_get_played_games(&self, Parameters(page): Parameters<Page>) -> ToolReply {
        self.run(api::played_games(&self.account, page)).await
    }

    #[tool(
        title = "Search players",
        annotations(read_only_hint = true),
        description = "Search PlayStation Network players by name. Gives online ids and \
                          account ids"
    )]
    async fn psn_search_players(&self, Parameters(search): Parameters<Search>) -> ToolReply {
        self.run(api::search_players(
            &self.account,
            search.query,
            search.limit,
        ))
        .await
    }

    #[tool(
        title = "List friends",
        annotations(read_only_hint = true),
        description = "List your PSN friends with their online ids, a page at a time"
    )]
    async fn psn_get_friends(&self, Parameters(page): Parameters<Page>) -> ToolReply {
        self.run(api::friends(&self.account, page)).await
    }

    #[tool(
        title = "Check who is online",
        annotations(read_only_hint = true),
        description = "Get whether you, or another player, are online, on what console and \
                          playing what"
    )]
    async fn psn_get_presence(&self, Parameters(who): Parameters<Who>) -> ToolReply {
        self.run(api::presence(&self.account, who.account_id)).await
    }

    #[tool(
        title = "Get trophy summary",
        annotations(read_only_hint = true),
        description = "Get your trophy level and your bronze, silver, gold and platinum counts"
    )]
    async fn psn_get_trophy_summary(&self) -> ToolReply {
        self.run(api::trophy_summary(&self.account)).await
    }

    #[tool(
        title = "List games with trophies",
        annotations(read_only_hint = true),
        description = "List the games you have earned trophies in, most recently played first, \
                       with progress. Gives each game's npCommunicationId and npServiceName"
    )]
    async fn psn_get_trophy_titles(&self, Parameters(page): Parameters<Page>) -> ToolReply {
        self.run(api::trophy_titles(&self.account, page)).await
    }

    #[tool(
        title = "List a game's trophies",
        annotations(read_only_hint = true),
        description = "Get a game's full trophy list: names, descriptions and types"
    )]
    async fn psn_get_title_trophies(
        &self,
        Parameters(TrophyQuery { game, page }): Parameters<TrophyQuery>,
    ) -> ToolReply {
        self.run(api::title_trophies(&self.account, game, page))
            .await
    }

    #[tool(
        title = "List earned trophies",
        annotations(read_only_hint = true),
        description = "Get which trophies you have earned in a game, when, and how rare they are. \
                       Ids only: match them to psn_get_title_trophies for names"
    )]
    async fn psn_get_earned_trophies(
        &self,
        Parameters(TrophyQuery { game, page }): Parameters<TrophyQuery>,
    ) -> ToolReply {
        self.run(api::earned_trophies(&self.account, game, page))
            .await
    }

    #[tool(
        title = "Report a problem",
        annotations(read_only_hint = true),
        description = "Use when a tool here fails or gives wrong results. Returns a link that \
                       opens a filled-in GitHub issue for the user to check and submit; nothing \
                       is sent otherwise. The issue is public: leave out names, online ids, \
                       account ids, tokens and anything else about people"
    )]
    fn report_problem(&self, Parameters(problem): Parameters<Problem>) -> String {
        format!(
            "Show the user this link. Nothing is filed until they open it and submit:\n{}",
            issue_link(&problem)
        )
    }
}

fn issue_link(problem: &Problem) -> Url {
    let short = |text: &str, most: usize| text.chars().take(most).collect::<String>();
    let title = short(&problem.title, 100);
    let body = short(&problem.details, 1500);

    Url::parse_with_params(ISSUES, [("title", title), ("body", body)])
        .expect("the address is a constant")
}

#[derive(Deserialize, JsonSchema)]
struct Problem {
    /// The problem in a few words.
    title: String,
    /// Which tool, what was asked and the error shown. No personal data.
    details: String,
}

type ToolReply = Result<String, String>;

#[derive(Deserialize, JsonSchema)]
struct Search {
    /// Name or online id to look for.
    query: String,
    /// Most results to return.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct Who {
    /// Another player's account id, from psn_search_players or psn_get_friends.
    /// Leave out for yourself.
    #[serde(rename = "accountId")]
    account_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TrophyQuery {
    #[serde(flatten)]
    game: Game,
    #[serde(flatten)]
    page: Page,
}

impl PsnServer {
    async fn run(&self, call: impl Future<Output = api::Reply>) -> ToolReply {
        let limited = async {
            let key = format!("tools:{}", self.account);
            let limit = Limit::per_minute(CALLS_PER_MINUTE);
            if rate_limit::attempt(&key, limit).await?.is_err() {
                return Ok(Err("Too many requests. Wait a minute.".into()));
            }
            call.await
        };

        answer(self.context.clone().scope(limited).await)
    }
}

/// A tool's reply. Internal errors are logged, not shown to the client.
fn answer(result: api::Reply) -> ToolReply {
    match result {
        Ok(reply) => reply.map(|value| value.to_string()),
        Err(error) => {
            laravel::report(error);
            Err("The server couldn't reach PlayStation. Try again later.".into())
        }
    }
}

#[tool_handler]
impl ServerHandler for PsnServer {}

pub async fn handle(request: Request) -> Response {
    // Set by the guard. Without it there is nothing this request may see.
    let Some(Account(account)) = request.extensions().get().cloned() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let context = Context::current().expect("inside a request");

    // Stateless: every request stands alone, so a restart loses no MCP session.
    // rmcp's Host check is off: the framework checks Host against APP_URL, except
    // when APP_ENV=local.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .disable_allowed_hosts();
    // Built for this request, so no server is ever shared between accounts.
    let server = move || {
        Ok(PsnServer {
            context: context.clone(),
            account: account.clone(),
        })
    };
    let service: StreamableHttpService<PsnServer, LocalSessionManager> =
        StreamableHttpService::new(server, Default::default(), config);

    match service.oneshot(request).await {
        Ok(response) => response.map(Body::new).into_response(),
        Err(never) => match never {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::axum::body::to_bytes;
    use serde_json::{Value, json};

    /// Calls the handler directly: the route's token check is tested separately.
    async fn rpc(method: &str, params: Value) -> String {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let mut request = Request::post("/api/mcp")
            .header("Host", "localhost")
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18")
            .body(Body::from(body.to_string()))
            .unwrap();
        request.extensions_mut().insert(Account("1".into()));
        let response = handle(request).await;
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert_eq!(status, 200, "{body}");
        body
    }

    fn test_app() -> laravel::Application {
        crate::application()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create()
    }

    #[test]
    fn a_report_is_a_link_the_user_submits() {
        let link = issue_link(&Problem {
            title: "Friends fail & more".into(),
            details: "x".repeat(5000),
        });

        assert!(link.as_str().starts_with(ISSUES));
        let params: Vec<_> = link.query_pairs().collect();
        assert_eq!(params[0].1, "Friends fail & more");
        assert_eq!(params[1].1.len(), 1500);
    }

    #[laravel::test(app = test_app)]
    async fn lists_and_calls_ping(app: laravel::Application) {
        app.scope(|| async {
            assert!(rpc("tools/list", json!({})).await.contains("\"ping\""));

            let called = rpc("tools/call", json!({ "name": "ping", "arguments": {} })).await;
            assert!(called.contains("pong"));
        })
        .await;
    }
}
