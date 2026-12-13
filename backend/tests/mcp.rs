//! The MCP endpoint over real HTTP: discovery, the OAuth challenges ChatGPT
//! and Claude rely on, and a tool call whose numbers match the app's.

use axum::http::HeaderValue;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::net::TcpListener;

use tradstry::{
    app::{self, AppState, Services},
    auth::test_jwt::{self, ISSUER},
    mcp::McpSettings,
};

async fn spawn(pool: PgPool) -> String {
    spawn_with_clients(
        pool,
        vec!["https://claude.ai/oauth/claude-code-client-metadata".into()],
    )
    .await
}

async fn spawn_with_clients(pool: PgPool, write_clients: Vec<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let services = Services {
        verifier: test_jwt::connected_app_verifier(),
        mcp: Some(McpSettings {
            public_origin: origin.clone(),
            issuer: ISSUER.to_owned(),
            write_clients,
            verifier: test_jwt::connected_app_verifier(),
        }),
        ..app::test_services(pool)
    };
    let router = app::router(
        AppState::new(services),
        vec![HeaderValue::from_static("http://localhost:5173")],
    );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    origin
}

fn call(method: &str, params: Value) -> Value {
    let mut params = params;
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1.0" },
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

async fn mcp(origin: &str, token: Option<&str>, method: &str, params: Value) -> reqwest::Response {
    let mut request = reqwest::Client::new()
        .post(format!("{origin}/mcp"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", method)
        .json(&call(method, params.clone()));
    if let Some(name) = params.get("name").and_then(Value::as_str) {
        request = request.header("Mcp-Name", name);
    }
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    request.send().await.unwrap()
}

async fn graphql(origin: &str, token: &str, query: &str, variables: Value) -> Value {
    let body: Value = reqwest::Client::new()
        .post(format!("{origin}/graphql"))
        .bearer_auth(token)
        .json(&json!({ "query": query, "variables": variables }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(body["errors"].is_null(), "{body}");
    body["data"].clone()
}

fn challenge(response: &reqwest::Response) -> String {
    response.headers()["www-authenticate"]
        .to_str()
        .unwrap()
        .to_owned()
}

#[sqlx::test]
async fn metadata_points_clients_at_stytch(pool: PgPool) {
    let origin = spawn(pool).await;
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        let metadata: Value = reqwest::get(format!("{origin}{path}"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            metadata,
            json!({
                "resource": format!("{origin}/mcp"),
                "authorization_servers": [ISSUER],
                "scopes_supported": ["tradstry:read"],
                "bearer_methods_supported": ["header"],
                "resource_name": "Tradstry",
            }),
            "{path}"
        );
    }
}

#[sqlx::test]
async fn calls_without_a_usable_token_are_challenged(pool: PgPool) {
    let origin = spawn(pool).await;
    let metadata =
        format!(r#"resource_metadata="{origin}/.well-known/oauth-protected-resource/mcp""#);

    let anonymous = mcp(&origin, None, "tools/list", json!({})).await;
    assert_eq!(anonymous.status(), 401);
    assert_eq!(
        challenge(&anonymous),
        format!(r#"Bearer {metadata}, scope="tradstry:read""#)
    );

    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    let refused = mcp(&origin, Some(&website), "tools/list", json!({})).await;
    assert_eq!(
        refused.status(),
        401,
        "a website session token is not an MCP token"
    );
    assert!(challenge(&refused).contains(r#"error="invalid_token""#));

    let read_less = test_jwt::connected_app_token("user-1", "openid email");
    let forbidden = mcp(&origin, Some(&read_less), "tools/list", json!({})).await;
    assert_eq!(forbidden.status(), 403);
    assert!(challenge(&forbidden).contains(r#"error="insufficient_scope""#));

    let stranger = test_jwt::connected_app_token("user-nobody", "tradstry:read");
    let no_account = mcp(&origin, Some(&stranger), "tools/list", json!({})).await;
    assert_eq!(no_account.status(), 403);
    let body: Value = no_account.json().await.unwrap();
    assert_eq!(body["error"], "account_required");
}

#[sqlx::test]
async fn get_overview_answers_with_the_apps_numbers(pool: PgPool) {
    let origin = spawn(pool).await;
    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    let workspace = graphql(
        &origin,
        &website,
        r#"mutation { createWorkspace(name: "Paper") { id } }"#,
        json!({}),
    )
    .await["createWorkspace"]["id"]
        .clone();
    const ADD_FILL: &str = "mutation Add($w: ID!, $input: ManualFillInputObject!) { addManualFill(workspaceId: $w, input: $input) }";
    for (side, price, at) in [
        ("BUY", "100", "2026-01-02T15:00:00Z"),
        ("SELL", "110", "2026-01-05T15:00:00Z"),
    ] {
        graphql(
            &origin,
            &website,
            ADD_FILL,
            json!({"w": workspace, "input": {"instrument": {"assetClass": "STOCK", "symbol": "aapl"},
                "side": side, "quantity": "10", "price": price, "fee": "1", "executedAt": at}}),
        )
        .await;
    }

    let token = test_jwt::connected_app_token("user-1", "openid tradstry:read");
    let listed: Value = mcp(&origin, Some(&token), "tools/list", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "get_overview")
        .unwrap();
    assert_eq!(tool["annotations"]["readOnlyHint"], true);

    let called = mcp(
        &origin,
        Some(&token),
        "tools/call",
        json!({ "name": "get_overview", "arguments": { "period": "all", "workspace": "paper" } }),
    )
    .await;
    assert_eq!(called.status(), 200);
    let result: Value = called.json().await.unwrap();
    let structured = &result["result"]["structuredContent"]["data"];
    assert_eq!(
        (
            &structured["trades"],
            &structured["net"],
            &structured["workspace"]
        ),
        (&json!(1), &json!("98.00"), &json!("Paper")),
        "the same 100 profit less 2 in fees the app shows"
    );
    let summary = result["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        summary.starts_with("All time across Paper: 1 closed trade, net +$98.00"),
        "{summary}"
    );

    let unknown = mcp(
        &origin,
        Some(&token),
        "tools/call",
        json!({ "name": "get_overview", "arguments": { "workspace": "Live" } }),
    )
    .await
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(unknown["result"]["isError"], true);
    let text = unknown["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with(r#"No workspace called "Live". Your workspaces:"#)
            && text.contains("Paper"),
        "{text}"
    );
}

/// Calls one tool and returns its result: `structuredContent`, `content` and `isError`.
async fn tool(origin: &str, token: &str, name: &str, arguments: Value) -> Value {
    let response = mcp(
        origin,
        Some(token),
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await;
    assert_eq!(response.status(), 200, "{name}");
    let body: Value = response.json().await.unwrap();
    assert!(body["error"].is_null(), "{name}: {body}");
    body["result"].clone()
}

fn text(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

const ADD_FILL: &str = "mutation Add($w: ID!, $input: ManualFillInputObject!) { addManualFill(workspaceId: $w, input: $input) }";

/// A Paper workspace with an AAPL winner, an MSFT loser and an open TSLA position.
async fn seed(origin: &str, website: &str) -> Value {
    let workspace = graphql(
        origin,
        website,
        r#"mutation { createWorkspace(name: "Paper") { id } }"#,
        json!({}),
    )
    .await["createWorkspace"]["id"]
        .clone();
    for (symbol, side, quantity, price, at) in [
        ("aapl", "BUY", "10", "100", "2026-01-05T15:00:00Z"),
        ("aapl", "SELL", "10", "110", "2026-01-05T17:00:00Z"),
        ("msft", "BUY", "5", "200", "2026-01-06T15:00:00Z"),
        ("msft", "SELL", "5", "190", "2026-01-06T16:00:00Z"),
        ("tsla", "BUY", "2", "300", "2026-01-07T15:00:00Z"),
    ] {
        graphql(
            origin,
            website,
            ADD_FILL,
            json!({"w": workspace, "input": {"instrument": {"assetClass": "STOCK", "symbol": symbol},
                "side": side, "quantity": quantity, "price": price, "fee": "0", "executedAt": at}}),
        )
        .await;
    }
    workspace
}

#[sqlx::test]
async fn every_tool_and_prompt_is_listed_with_its_permission(pool: PgPool) {
    let origin = spawn(pool).await;
    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    graphql(&origin, &website, "{ me { id } }", json!({})).await;
    let token = test_jwt::connected_app_token("user-1", "tradstry:read");

    let listed: Value = mcp(&origin, Some(&token), "tools/list", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let tools = listed["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "analyze",
            "get_overview",
            "get_playbooks",
            "get_trades",
            "journal_trade",
            "manage_playbook",
            "plan_trade",
            "save_plan"
        ]
    );
    for tool in tools {
        let writes = ["journal_trade", "manage_playbook", "save_plan"]
            .contains(&tool["name"].as_str().unwrap());
        assert_eq!(
            tool["annotations"]["readOnlyHint"], !writes,
            "{}",
            tool["name"]
        );
        assert_eq!(tool["outputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["type"], "object", "{}", tool["name"]);
        if tool["name"] == "manage_playbook" {
            let schema = &tool["inputSchema"];
            let action = &schema["$defs"]["Manage"]["oneOf"];
            assert!(
                action.as_array().is_some_and(|choices| choices
                    .iter()
                    .all(|v| v["properties"]["target"]["const"].is_string()
                        && v["required"].as_array().unwrap().contains(&json!("target")))),
                "{schema}"
            );
            assert!(schema["$defs"]["Definition"]["properties"]["variations"].is_object());
            for field in ["name", "position", "entry_rules", "exit_rules"] {
                assert!(schema["$defs"]["VariationFields"]["properties"][field].is_object());
            }
        }
        if ["get_playbooks", "get_trades", "journal_trade", "analyze"]
            .contains(&tool["name"].as_str().unwrap())
        {
            assert!(
                tool["inputSchema"].to_string().contains("\"variation_id\""),
                "{} must advertise its variation input",
                tool["name"]
            );
        }
        let scopes = &tool["_meta"]["securitySchemes"][0]["scopes"];
        assert_eq!(
            scopes.as_array().unwrap().len(),
            if writes { 2 } else { 1 },
            "{}",
            tool["name"]
        );
    }

    let prompts: Value = mcp(&origin, Some(&token), "prompts/list", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let mut prompt_names: Vec<&str> = prompts["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    prompt_names.sort_unstable();
    assert_eq!(
        prompt_names,
        ["premarket_plan", "trade_postmortem", "weekly_review"]
    );
    let weekly: Value = mcp(
        &origin,
        Some(&token),
        "prompts/get",
        json!({ "name": "weekly_review", "arguments": { "workspace": "Paper" } }),
    )
    .await
    .json()
    .await
    .unwrap();
    let message = weekly["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("period_review") && message.contains("\"Paper\""),
        "{message}"
    );
}

#[sqlx::test]
async fn read_tools_answer_from_the_journal(pool: PgPool) {
    let origin = spawn(pool).await;
    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    let workspace = seed(&origin, &website).await;
    let token = test_jwt::connected_app_token("user-1", "tradstry:read");

    let first = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","date_basis":"executed","limit":1}),
    )
    .await;
    let cursor = &first["structuredContent"]["data"]["nextCursor"];
    let next = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","date_basis":"executed","limit":1,"cursor":cursor}),
    )
    .await;
    assert_eq!(next["structuredContent"]["data"]["total"], 3);
    assert_eq!(
        next["structuredContent"]["data"]["trades"][0]["symbol"],
        "MSFT"
    );
    let changed = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","symbol":"MSFT","cursor":cursor}),
    )
    .await;
    assert_eq!(changed["isError"], true);
    let by_symbol = tool(
        &origin,
        &token,
        "analyze",
        json!({ "mode":"breakdown","dimension": "symbol", "period": "all" }),
    )
    .await;
    let groups: Vec<(String, String)> = by_symbol["structuredContent"]["data"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["group"].as_str().unwrap().to_owned(),
                g["net"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let app = graphql(
        &origin,
        &website,
        "query($w: ID) { tradeStats(workspaceId: $w) { bySymbol { key net } } }",
        json!({"w": workspace}),
    )
    .await["tradeStats"]["bySymbol"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["key"].as_str().unwrap().to_owned(),
                g["net"].as_str().unwrap().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(groups, app, "analyze matches the app's numbers");
    assert!(
        text(&by_symbol).contains("Best: AAPL"),
        "{}",
        text(&by_symbol)
    );

    let edges = tool(
        &origin,
        &token,
        "analyze",
        json!({ "mode":"breakdown","dimension": "mistake", "period": "all" }),
    )
    .await;
    assert!(
        text(&edges).contains("no trades have a mistake recorded"),
        "{}",
        text(&edges)
    );

    let review = tool(
        &origin,
        &token,
        "analyze",
        json!({ "mode":"period_review","period": "all" }),
    )
    .await;
    let review_data = &review["structuredContent"]["data"];
    assert_eq!(review_data["bestTrades"][0]["symbol"], "AAPL");
    assert_eq!(review_data["worstTrades"][0]["symbol"], "MSFT");
    assert_eq!(review_data["unjournaledCount"], 2);
    assert_eq!(
        review_data["volume"]["total"], "4650.00",
        "includes the open TSLA entry"
    );
    assert_eq!(review_data["volume"]["capitalDeployed"], "2600.00");
    assert!(
        text(&review).contains("2 trades have no journal note yet"),
        "{}",
        text(&review)
    );

    let losers = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search", "outcome": "losers" }),
    )
    .await;
    assert_eq!(losers["structuredContent"]["data"]["total"], 1);
    assert_eq!(
        losers["structuredContent"]["data"]["trades"][0]["symbol"],
        "MSFT"
    );
    let early = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search", "to": "2026-01-05", "status": "closed" }),
    )
    .await;
    assert_eq!(
        early["structuredContent"]["data"]["total"], 1,
        "opened by the end of Jan 5, New York time"
    );
    let bad_date = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search", "from": "last week" }),
    )
    .await;
    assert_eq!(bad_date["isError"], true);

    let aapl_id = losers["structuredContent"]["data"]["trades"][0]["id"].clone();
    let trade = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"detail", "trade_id": aapl_id }),
    )
    .await;
    assert_eq!(
        trade["structuredContent"]["data"]["fills"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(text(&trade).contains("No journal note yet"));

    let open = tool(&origin, &token, "get_trades", json!({"mode":"positions"})).await;
    assert_eq!(
        open["structuredContent"]["data"]["positions"][0]["symbol"],
        "TSLA"
    );
    assert!(text(&open).contains("no current prices"), "{}", text(&open));

    let sized = tool(
        &origin,
        &token,
        "plan_trade", json!({"mode":"size","plan":{ "symbol": "nvda", "side": "long", "entry": 100, "stop": 95, "target": 110, "risk_dollars": 200, "workspace": "Paper" }}),
    )
    .await;
    assert_eq!(sized["structuredContent"]["data"]["quantity"], "40");
    assert_eq!(sized["structuredContent"]["data"]["rewardToRisk"], "2");
    let no_balance = tool(
        &origin,
        &token,
        "plan_trade", json!({"mode":"size","plan":{ "symbol": "nvda", "side": "long", "entry": 100, "stop": 95, "risk_percent": 1, "workspace": "Paper" }}),
    )
    .await;
    assert_eq!(no_balance["structuredContent"]["status"], "needs_input");
    assert!(
        text(&no_balance).contains("no account balance"),
        "{}",
        text(&no_balance)
    );
}

#[sqlx::test]
async fn writes_need_the_write_permission(pool: PgPool) {
    let legacy = spawn_with_clients(pool.clone(), vec![]).await;
    let origin = spawn(pool).await;
    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    seed(&origin, &website).await;
    let reader = test_jwt::connected_app_token("user-1", "tradstry:read");
    let old_grant = test_jwt::connected_app_token("user-1", "tradstry:read tradstry:write");
    let refused = mcp(
        &legacy,
        Some(&old_grant),
        "tools/call",
        json!({"name":"manage_playbook","arguments":{}}),
    )
    .await;
    assert_eq!(refused.status(), 403);
    assert_eq!(
        refused.json::<Value>().await.unwrap()["error"],
        "consent_required"
    );
    for name in ["manage_playbook", "journal_trade", "save_plan"] {
        let refused = mcp(
            &origin,
            Some(&reader),
            "tools/call",
            json!({ "name": name, "arguments": { "trade_id": "x", "note": "hi" } }),
        )
        .await;
        assert_eq!(refused.status(), 403);
        let header = challenge(&refused);
        assert!(header.contains(r#"error="insufficient_scope""#), "{header}");
        assert!(
            header.contains(r#"scope="tradstry:read tradstry:write""#),
            "{header}"
        );
    }
    let reads_still_work = tool(&origin, &reader, "plan_trade", json!({"mode":"list"})).await;
    assert_eq!(reads_still_work["isError"], false);
}

#[sqlx::test]
async fn journal_patches_preserve_history_and_confirm_replacements(pool: PgPool) {
    let origin = spawn(pool).await;
    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    let workspace = seed(&origin, &website).await;
    let writer = test_jwt::connected_app_token("user-1", "tradstry:read tradstry:write");
    let search = json!({"mode":"search","symbol":"MSFT"});
    let found = tool(&origin, &writer, "get_trades", search.clone()).await;
    let msft = found["structuredContent"]["data"]["trades"][0]["id"].clone();
    graphql(
        &origin,&website,
        "mutation($w:ID!,$t:ID!){
            saveTradeAnnotation(workspaceId:$w,tradeId:$t,input:{behavior:{conviction:2,revengeTrade:true}}){version}
        }",
        json!({"w":workspace,"t":msft}),
    ).await;
    let found = tool(&origin, &writer, "get_trades", search).await;
    let row = &found["structuredContent"]["data"]["trades"][0];
    let edge = tool(
        &origin,
        &writer,
        "manage_playbook",
        json!({
            "operation_id":tradstry::db::new_id(),
            "command":{
                "target":"label","action":"create","kind":"edge",
                "fields":{"name":"Gap fill"}
            }
        }),
    )
    .await;
    assert_eq!(edge["structuredContent"]["status"], "saved", "{edge}");
    let edge_id = &edge["structuredContent"]["data"]["id"];
    let created = tool(
        &origin,
        &writer,
        "manage_playbook",
        json!({
            "operation_id":tradstry::db::new_id(),
            "command":{
                "target":"playbook","action":"create",
                "fields":{"name":"ORB",
                "entry_rules":[{"text":"Wait for open"}],
                "exit_rules":[{"text":"Use stop"}],"edge_ids":[edge_id]}
            }
        }),
    )
    .await;
    assert_eq!(created["structuredContent"]["status"], "saved", "{created}");
    let book = &created["structuredContent"]["data"];
    let enter = &book["entryRules"][0]["id"];
    let exit = &book["exitRules"][0]["id"];
    let mut command = json!({
        "operation_id":row["operationId"],
        "command":{
            "trade_id":msft,"revision":row["revision"],"note":"Chased the open.",
            "create_mistakes":["Chased entry"],
            "playbook":{
                "action":"apply","playbook_id":book["id"],"version":1,
                "edge_ids":[edge_id],"entry_tactic_ids":[]
            },
            "answers":[{"rule_id":enter,"state":"followed"}]
        }
    });
    let missing = tool(&origin, &writer, "journal_trade", command.clone()).await;
    assert_eq!(
        missing["structuredContent"]["status"], "needs_input",
        "{missing}"
    );
    let labels = tool(
        &origin,
        &writer,
        "get_playbooks",
        json!({"mode":"labels","kind":"mistake"}),
    )
    .await;
    assert_eq!(
        labels["structuredContent"]["data"]["total"], 0,
        "incomplete operation must roll back labels"
    );
    command["command"]["save_partial"] = json!(true);
    let (first, retry) = tokio::join!(
        tool(&origin, &writer, "journal_trade", command.clone()),
        tool(&origin, &writer, "journal_trade", command.clone())
    );
    let (first, retry) = if first["structuredContent"]["status"] == "saved" {
        (first, retry)
    } else {
        (retry, first)
    };
    assert_eq!(first["structuredContent"]["status"], "saved", "{first}");
    assert_eq!(retry["structuredContent"]["status"], "replayed", "{retry}");
    assert_eq!(
        first["structuredContent"]["data"]["trade"]["pendingRules"],
        1
    );
    let queue = json!({"mode":"review_queue","date":"2026-01-06","workspace":"Paper"});
    let pending = tool(&origin, &writer, "get_trades", queue.clone()).await;
    let item = &pending["structuredContent"]["data"]["trades"][0];
    assert_eq!(item["review"]["pending"][0]["id"], *exit, "{pending}");
    let second = tool(
        &origin,
        &writer,
        "journal_trade",
        json!({
            "operation_id":item["operationId"],
            "command":{
                "trade_id":msft,"revision":item["revision"],
                "note":"Size was right.",
                "answers":[{"rule_id":exit,"state":"followed"}]
            }
        }),
    )
    .await;
    assert_eq!(
        second["structuredContent"]["data"]["review"]["overall"]["followed"], 2,
        "{second}"
    );
    let complete = tool(&origin, &writer, "get_trades", queue).await;
    assert_eq!(complete["structuredContent"]["data"]["total"], 0);
    let detail = tool(
        &origin,
        &writer,
        "get_trades",
        json!({"mode":"detail","trade_id":msft}),
    )
    .await;
    let note = detail["structuredContent"]["data"]["note"]
        .as_str()
        .unwrap();
    assert_eq!(note.matches("Chased the open.").count(), 1);
    assert!(
        note.contains("Chased the open.") && note.contains("Size was right."),
        "appending keeps the first note: {note}"
    );
    assert_eq!(
        second["structuredContent"]["data"]["trade"]["mistakes"],
        json!(["Chased entry"]),
        "labels stay"
    );

    let app = graphql(
        &origin,
        &website,
        "query($w: ID!) { trades(workspaceId: $w, filter: { symbol: \"MSFT\" }) { items { annotation { mistakes { name } edges { name } behavior { conviction revengeTrade } } } } }",
        json!({"w": workspace}),
    )
    .await;
    assert_eq!(
        app["trades"]["items"][0]["annotation"],
        json!({ "mistakes": [{"name": "Chased entry"}], "edges": [{"name": "Gap fill"}], "behavior": {"conviction": 2, "revengeTrade": true} })
    );
    let by_mistake = tool(
        &origin,
        &writer,
        "get_trades",
        json!({"mode":"search", "label": "chased entry" }),
    )
    .await;
    assert_eq!(
        by_mistake["structuredContent"]["data"]["total"], 1,
        "labels are found by name, any case"
    );

    let report = tool(
        &origin,
        &writer,
        "analyze",
        json!({"mode":"playbooks","adherence":"all_followed","rank_by":"net"}),
    )
    .await;
    assert_eq!(
        report["structuredContent"]["data"]["playbooks"][0]["selected"]["closed"], 1,
        "{report}"
    );
    let current = &detail["structuredContent"]["data"];
    let mut edit = json!({"operation_id":current["operationId"],"command":{"trade_id":msft,"revision":current["revision"],"answers":[{"rule_id":exit,"state":"broken"}]}});
    let preview = tool(&origin, &writer, "journal_trade", edit.clone()).await;
    assert_eq!(
        preview["structuredContent"]["status"], "confirmation_required",
        "{preview}"
    );
    edit["confirmation_token"] = preview["structuredContent"]["data"]["confirmationToken"].clone();
    let mut wrong = edit.clone();
    wrong["command"]["note"] = json!("Not approved");
    assert_eq!(
        tool(&origin, &writer, "journal_trade", wrong).await["isError"],
        true
    );
    let mut stale = edit.clone();
    stale["operation_id"] = json!(tradstry::db::new_id());
    stale.as_object_mut().unwrap().remove("confirmation_token");
    let old_preview = tool(&origin, &writer, "journal_trade", stale.clone()).await;
    stale["confirmation_token"] =
        old_preview["structuredContent"]["data"]["confirmationToken"].clone();
    let confirmed = tool(&origin, &writer, "journal_trade", edit).await;
    assert_eq!(
        confirmed["structuredContent"]["data"]["review"]["overall"]["broken"], 1,
        "{confirmed}"
    );
    let rejected = tool(&origin, &writer, "journal_trade", stale).await;
    assert_eq!(
        rejected["structuredContent"]["data"]["code"], "conflict",
        "{rejected}"
    );
}

#[sqlx::test]
async fn changed_balance_requires_approval_before_a_plan_is_saved_and_linked(pool: PgPool) {
    let origin = spawn(pool).await;
    let website = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    let workspace = seed(&origin, &website).await;
    let writer = test_jwt::connected_app_token("user-1", "tradstry:read tradstry:write");
    let rule = "mutation($w:ID!,$input:PlanningRuleInput!){savePlanningRule(workspaceId:$w,input:$input){balance}}";
    graphql(
        &origin,
        &website,
        rule,
        json!({"w":workspace,"input":{"manualBalance":"5000","riskPercent":"1"}}),
    )
    .await;
    let idea = json!({"symbol":"tsla","side":"long","entry":300,"stop":290,"workspace":"Paper"});
    let sized = tool(
        &origin,
        &writer,
        "plan_trade",
        json!({"mode":"size","plan":idea}),
    )
    .await;
    let size = &sized["structuredContent"]["data"];
    assert_eq!(size["quantity"], "5", "{sized}");
    graphql(
        &origin,
        &website,
        rule,
        json!({"w":workspace,"input":{"manualBalance":"10000","riskPercent":"1"}}),
    )
    .await;
    let mut create = json!({
        "operation_id":size["operationId"],
        "command":{"action":"create","plan":idea,"note":"Base breakout","calculation_fingerprint":size["calculationFingerprint"]}
    });
    let resized = tool(&origin, &writer, "save_plan", create.clone()).await;
    assert_eq!(
        resized["structuredContent"]["status"], "confirmation_required",
        "{resized}"
    );
    create["confirmation_token"] =
        resized["structuredContent"]["data"]["confirmationToken"].clone();
    let saved = tool(&origin, &writer, "save_plan", create.clone()).await;
    assert_eq!(
        saved["structuredContent"]["data"]["quantity"], "10",
        "{saved}"
    );
    assert_eq!(
        tool(&origin, &writer, "save_plan", create).await["structuredContent"]["status"],
        "replayed"
    );
    let plan_id = saved["structuredContent"]["data"]["planId"].clone();
    let open_plans = tool(&origin, &writer, "plan_trade", json!({"mode":"list"})).await;
    assert_eq!(open_plans["structuredContent"]["data"]["total"], 1);
    let plan = tool(
        &origin,
        &writer,
        "plan_trade",
        json!({"mode":"detail","plan_id":plan_id}),
    )
    .await;
    assert_eq!(plan["structuredContent"]["data"]["note"], "Base breakout");
    let open = tool(&origin, &writer, "get_trades", json!({"mode":"positions"})).await;
    let position = &open["structuredContent"]["data"]["positions"][0];
    let tsla = &position["id"];
    let linked = tool(
        &origin,
        &writer,
        "save_plan",
        json!({
            "operation_id":position["operationId"],
            "command":{
                "action":"link","plan_id":plan_id,
                "plan_revision":plan["structuredContent"]["data"]["revision"],"trade_id":tsla,
                "trade_revision":position["revision"]
            }
        }),
    )
    .await;
    assert_eq!(linked["isError"], false, "{}", text(&linked));
    let trade = tool(
        &origin,
        &writer,
        "get_trades",
        json!({"mode":"detail", "trade_id": tsla }),
    )
    .await["structuredContent"]["data"]
        .clone();
    assert_eq!(
        (&trade["initialStop"], &trade["plannedRisk"]),
        (&json!("290"), &json!("100.00"))
    );
    assert_eq!(trade["plan"]["note"], "Base breakout");
    let none_open = tool(&origin, &writer, "plan_trade", json!({"mode":"list"})).await;
    assert_eq!(none_open["structuredContent"]["data"]["plans"], json!([]));
}
#[sqlx::test]
async fn mcp_selects_and_confirms_variations_without_resetting_an_identical_choice(pool: PgPool) {
    let origin = spawn(pool).await;
    let web = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    let workspace = seed(&origin, &web).await;
    let token = test_jwt::connected_app_token("user-1", "tradstry:read tradstry:write");
    let created=tool(&origin,&token,"manage_playbook",json!({"operation_id":tradstry::db::new_id(),"command":{
        "target":"playbook","action":"create","fields":{
            "name":"Opening range","entry_rules":[{"text":"Shared entry"}],"exit_rules":[{"text":"Shared exit"}],
            "variations":[
                {"action":"create","fields":{"name":"Breakout","entry_rules":[{"text":"Breakout entry"}]}},
                {"action":"create","fields":{"name":"Pullback","entry_rules":[{"text":"Pullback entry"}]}}
            ]
        }
    }})).await;
    assert_eq!(created["structuredContent"]["status"], "saved", "{created}");
    let b = &created["structuredContent"]["data"];
    let variation = &b["variations"][1]["id"];
    let detail = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":b["id"],"variation_id":variation}),
    )
    .await;
    let effective = &detail["structuredContent"]["data"]["effective"];
    assert_eq!(effective["entryRules"].as_array().unwrap().len(), 2);
    assert_eq!(effective["exitRules"].as_array().unwrap().len(), 1);
    let found = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","symbol":"AAPL"}),
    )
    .await;
    let t = &found["structuredContent"]["data"]["trades"][0];
    let mut request = json!({"operation_id":t["operationId"],"command":{
        "trade_id":t["id"],"revision":t["revision"],
        "playbook":{"action":"apply","playbook_id":b["id"],"version":1,"edge_ids":[],"entry_tactic_ids":[]}
    }});
    let missing = tool(&origin, &token, "journal_trade", request.clone()).await;
    assert_eq!(
        missing["structuredContent"]["status"], "needs_input",
        "{missing}"
    );
    request["command"]["playbook"]["variation_id"] = variation.clone();
    request["command"]["answers"] = json!(
        effective["entryRules"]
            .as_array()
            .unwrap()
            .iter()
            .chain(effective["exitRules"].as_array().unwrap())
            .map(|r| json!({"rule_id":r["id"],"state":"followed"}))
            .collect::<Vec<_>>()
    );
    let saved = tool(&origin, &token, "journal_trade", request.clone()).await;
    assert_eq!(
        saved["structuredContent"]["data"]["review"]["overall"]["followed"], 3,
        "{saved}"
    );
    assert_eq!(
        tool(&origin, &token, "journal_trade", request.clone()).await["structuredContent"]["status"],
        "replayed"
    );
    let report = tool(
        &origin,
        &token,
        "analyze",
        json!({"mode":"playbooks","playbook_id":b["id"],"variation_id":variation,"period":"all"}),
    )
    .await;
    let selected = &report["structuredContent"]["data"]["playbooks"][0]["selected"];
    assert_eq!(selected["closed"], 1, "{report}");
    assert_eq!(selected["net"], "100.00");
    let website=graphql(&origin,&web,"query($w:ID!){playbookStats(workspaceId:$w){closed net variations{variationId performance{closed net}}}}",json!({"w":workspace})).await;
    assert_eq!(
        website["playbookStats"][0]["variations"][0]["performance"]["net"],
        selected["net"]
    );
    assert_eq!(
        website["playbookStats"][0]["variations"][0]["variationId"],
        *variation
    );
    let mut same = request.clone();
    same["operation_id"] = json!(tradstry::db::new_id());
    same["command"]["revision"] = saved["structuredContent"]["data"]["trade"]["revision"].clone();
    same["command"].as_object_mut().unwrap().remove("answers");
    assert_eq!(
        tool(&origin, &token, "journal_trade", same.clone()).await["structuredContent"]["status"],
        "unchanged"
    );
    same["operation_id"] = json!(tradstry::db::new_id());
    same["command"]["playbook"]["variation_id"] = b["variations"][0]["id"].clone();
    let preview = tool(&origin, &token, "journal_trade", same.clone()).await;
    assert_eq!(
        preview["structuredContent"]["status"], "confirmation_required",
        "{preview}"
    );
    same["confirmation_token"] = preview["structuredContent"]["data"]["confirmationToken"].clone();
    let changed = tool(&origin, &token, "journal_trade", same).await;
    assert_eq!(
        changed["structuredContent"]["data"]["review"]["overall"]["pending"], 3,
        "{changed}"
    );

    let mut edit = json!({"operation_id":tradstry::db::new_id(),"command":{"target":"playbook","action":"edit","id":b["id"],"version":1,"fields":{
        "variations":[{"action":"edit","id":variation,"fields":{"entry_rules":[{"text":"New rule"}]}}]
    }}});
    let shown = tool(&origin, &token, "manage_playbook", edit.clone()).await;
    assert_eq!(
        shown["structuredContent"]["status"], "confirmation_required",
        "{shown}"
    );
    edit["confirmation_token"] = shown["structuredContent"]["data"]["confirmationToken"].clone();
    let updated = tool(&origin, &token, "manage_playbook", edit).await;
    assert_eq!(updated["structuredContent"]["status"], "saved", "{updated}");
}

async fn edit_playbook(origin: &str, token: &str, book: &Value, fields: Value) -> Value {
    let mut request = json!({"operation_id":tradstry::db::new_id(),"command":{
        "target":"playbook","action":"edit","id":book["id"],"version":book["version"],"fields":fields
    }});
    let preview = tool(origin, token, "manage_playbook", request.clone()).await;
    assert_eq!(
        preview["structuredContent"]["status"], "confirmation_required",
        "{preview}"
    );
    request["confirmation_token"] =
        preview["structuredContent"]["data"]["confirmationToken"].clone();
    let saved = tool(origin, token, "manage_playbook", request.clone()).await;
    assert_eq!(saved["structuredContent"]["status"], "saved", "{saved}");
    assert_eq!(
        tool(origin, token, "manage_playbook", request).await["structuredContent"]["status"],
        "replayed"
    );
    saved["structuredContent"]["data"].clone()
}

#[sqlx::test]
async fn variation_reads_and_search_preserve_archived_and_legacy_history(pool: PgPool) {
    let origin = spawn(pool).await;
    let web = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    seed(&origin, &web).await;
    let token = test_jwt::connected_app_token("user-1", "tradstry:read tradstry:write");
    let created = tool(&origin, &token, "manage_playbook", json!({"operation_id":tradstry::db::new_id(),"command":{
        "target":"playbook","action":"create","fields":{"name":"Range","entry_rules":[{"text":"Wait for confirmation"}]}
    }})).await;
    let mut book = created["structuredContent"]["data"].clone();
    let rule = book["entryRules"][0].clone();
    let found = tool(&origin, &token, "get_trades", json!({"mode":"search"})).await;
    let trades = found["structuredContent"]["data"]["trades"]
        .as_array()
        .unwrap();
    let legacy = trades.iter().find(|t| t["symbol"] == "MSFT").unwrap();
    let assigned = tool(&origin, &token, "journal_trade", json!({"operation_id":legacy["operationId"],"command":{
        "trade_id":legacy["id"],"revision":legacy["revision"],
        "playbook":{"action":"apply","playbook_id":book["id"],"version":book["version"],"edge_ids":[],"entry_tactic_ids":[]},
        "answers":[{"rule_id":rule["id"],"state":"followed"}]
    }})).await;
    assert_eq!(
        assigned["structuredContent"]["status"], "saved",
        "{assigned}"
    );
    let original_review = assigned["structuredContent"]["data"]["review"].clone();
    book = edit_playbook(&origin, &token, &book, json!({"variations":[
        {"action":"create","fields":{"name":"Breakout","entry_rules":[{"text":"Break the range"}]}},
        {"action":"create","fields":{"name":"Pullback"}}
    ]})).await;
    let variation = book["variations"][0]["id"].clone();
    let other_variation = book["variations"][1]["id"].clone();
    let detail = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":variation}),
    )
    .await;
    let data = &detail["structuredContent"]["data"];
    assert_eq!(data["assignable"], true);
    let own_rules = data["selectedVariation"]["entryRules"].clone();
    let answers = data["effective"]["entryRules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| json!({"rule_id":r["id"],"state":"followed"}))
        .collect::<Vec<_>>();
    let unassigned = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","review_status":"unassigned","variation_id":"none"}),
    )
    .await;
    assert_eq!(unassigned["structuredContent"]["data"]["total"], 0);
    for trade in trades.iter().filter(|t| t["symbol"] != "MSFT") {
        let saved = tool(&origin, &token, "journal_trade", json!({"operation_id":trade["operationId"],"command":{
            "trade_id":trade["id"],"revision":trade["revision"],
            "playbook":{"action":"apply","playbook_id":book["id"],"version":book["version"],"variation_id":variation,"edge_ids":[],"entry_tactic_ids":[]},
            "answers":answers
        }})).await;
        assert_eq!(saved["structuredContent"]["status"], "saved", "{saved}");
    }
    book = edit_playbook(
        &origin,
        &token,
        &book,
        json!({"variations":[{"action":"archive","id":variation}]}),
    )
    .await;
    let archived = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":variation}),
    )
    .await;
    let archived = &archived["structuredContent"]["data"];
    assert_eq!(archived["assignable"], false);
    assert!(archived["effective"].is_null());
    assert_eq!(archived["selectedVariation"]["archived"], true);
    assert_eq!(archived["selectedVariation"]["entryRules"], own_rules);
    assert_eq!(archived["entryRules"][0], rule);
    let first = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","playbook_id":book["id"],"variation_id":variation,"limit":1}),
    )
    .await;
    let first = &first["structuredContent"]["data"];
    assert_eq!(first["total"], 2);
    assert_eq!(first["variationFilter"], variation);
    let second = tool(&origin, &token, "get_trades", json!({"mode":"search","playbook_id":book["id"],"variation_id":variation,"limit":1,"cursor":first["nextCursor"]})).await;
    assert_eq!(second["structuredContent"]["data"]["total"], 2);
    assert_ne!(
        first["trades"][0]["id"],
        second["structuredContent"]["data"]["trades"][0]["id"]
    );
    for filter in [json!("none"), other_variation] {
        let changed = tool(&origin, &token, "get_trades", json!({"mode":"search","playbook_id":book["id"],"variation_id":filter,"limit":1,"cursor":first["nextCursor"]})).await;
        assert_eq!(changed["isError"], true);
    }
    let flat = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","playbook_id":book["id"],"variation_id":"none"}),
    )
    .await;
    assert_eq!(flat["structuredContent"]["data"]["total"], 1);
    assert_eq!(
        flat["structuredContent"]["data"]["trades"][0]["id"],
        legacy["id"]
    );
    let history = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"detail","trade_id":legacy["id"]}),
    )
    .await;
    assert_eq!(
        history["structuredContent"]["data"]["review"],
        original_review
    );
    let refused = tool(&origin, &token, "journal_trade", json!({"operation_id":tradstry::db::new_id(),"command":{
        "trade_id":legacy["id"],"revision":flat["structuredContent"]["data"]["trades"][0]["revision"],
        "playbook":{"action":"apply","playbook_id":book["id"],"version":book["version"],"variation_id":variation,"edge_ids":[],"entry_tactic_ids":[]}
    }})).await;
    assert_eq!(
        refused["structuredContent"]["data"]["code"],
        "INVALID_VARIATION"
    );
    let invalid = tool(
        &origin,
        &token,
        "get_trades",
        json!({"mode":"search","variation_id":"not-an-id"}),
    )
    .await;
    assert_eq!(invalid["isError"], true);
    let unknown = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":tradstry::db::new_id()}),
    )
    .await;
    assert_eq!(unknown["isError"], true);
    let stranger_web = test_jwt::session_token("user-2", "bob@example.com", "Bob");
    graphql(&origin, &stranger_web, "{ me { id } }", json!({})).await;
    let stranger = test_jwt::connected_app_token("user-2", "tradstry:read");
    let private = tool(
        &origin,
        &stranger,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":variation}),
    )
    .await;
    assert_eq!(private["isError"], true);
    let private = tool(
        &origin,
        &stranger,
        "get_trades",
        json!({"mode":"search","variation_id":variation}),
    )
    .await;
    assert_eq!(private["structuredContent"]["data"]["total"], 0);
}

#[sqlx::test]
async fn mcp_variation_edits_preserve_labels_rules_and_omitted_variations(pool: PgPool) {
    let origin = spawn(pool).await;
    let web = test_jwt::session_token("user-1", "ada@example.com", "Ada");
    graphql(&origin, &web, "{ me { id } }", json!({})).await;
    let token = test_jwt::connected_app_token("user-1", "tradstry:read tradstry:write");
    let mut labels = vec![];
    for (kind, name) in [("edge", "Volume"), ("entry_tactic", "Retest")] {
        let label = tool(
            &origin,
            &token,
            "manage_playbook",
            json!({"operation_id":tradstry::db::new_id(),"command":{
                "target":"label","action":"create","kind":kind,"fields":{"name":name}
            }}),
        )
        .await;
        assert_eq!(label["structuredContent"]["status"], "saved", "{label}");
        labels.push(label["structuredContent"]["data"]["id"].clone());
    }
    let created = tool(&origin, &token, "manage_playbook", json!({"operation_id":tradstry::db::new_id(),"command":{
        "target":"playbook","action":"create","fields":{
            "name":"Range","edge_ids":[labels[0]],"entry_tactic_ids":[labels[1]],
            "entry_rules":[{"text":"Wait for confirmation"}],"exit_rules":[{"text":"Respect the stop"}]
        }
    }})).await;
    let mut book = created["structuredContent"]["data"].clone();
    let shared = book["entryRules"][0].clone();
    book = edit_playbook(&origin, &token, &book, json!({"edge_ids":[],"entry_tactic_ids":[],"variations":[
        {"action":"create","fields":{"name":"Original setup","position":0,"edge_ids":[labels[0]],"entry_tactic_ids":[labels[1]]}},
        {"action":"create","fields":{"name":"Pullback","position":1,"entry_rules":[{"text":"Wait for a retest"}]}}
    ]})).await;
    let a = book["variations"][0]["id"].clone();
    let b = book["variations"][1]["id"].clone();
    assert_eq!(book["edges"], json!([]));
    assert_eq!(book["entryTactics"], json!([]));
    assert_eq!(book["variations"][0]["edges"][0]["id"], labels[0]);
    assert_eq!(book["variations"][0]["entryTactics"][0]["id"], labels[1]);
    let untouched = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":b}),
    )
    .await;
    let untouched = untouched["structuredContent"]["data"]["selectedVariation"].clone();
    let duplicate = tool(
        &origin,
        &token,
        "manage_playbook",
        json!({"operation_id":tradstry::db::new_id(),"command":{
            "target":"playbook","action":"edit","id":book["id"],"version":book["version"],"fields":{
                "variations":[{"action":"edit","id":a,"fields":{"entry_rules":[shared]}}]
            }
        }}),
    )
    .await;
    assert_eq!(
        duplicate["structuredContent"]["data"]["code"],
        "INVALID_RULE"
    );
    let unchanged = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":a}),
    )
    .await;
    assert_eq!(
        unchanged["structuredContent"]["data"]["version"],
        book["version"]
    );
    assert_eq!(
        unchanged["structuredContent"]["data"]["entryRules"],
        json!([shared])
    );
    assert_eq!(
        unchanged["structuredContent"]["data"]["selectedVariation"]["entryRules"],
        json!([])
    );
    book = edit_playbook(
        &origin,
        &token,
        &book,
        json!({"entry_rules":[],"variations":[
            {"action":"edit","id":a,"fields":{"name":"Breakout","entry_rules":[shared]}}
        ]}),
    )
    .await;
    let detail = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":a}),
    )
    .await;
    assert_eq!(
        detail["structuredContent"]["data"]["selectedVariation"]["entryRules"],
        json!([shared])
    );
    assert_eq!(
        detail["structuredContent"]["data"]["effective"]["entryRules"],
        json!([shared])
    );
    let retained = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":b}),
    )
    .await;
    assert_eq!(
        retained["structuredContent"]["data"]["selectedVariation"],
        untouched
    );
    book = edit_playbook(
        &origin,
        &token,
        &book,
        json!({"entry_rules":[shared],"variations":[
            {"action":"edit","id":a,"fields":{"entry_rules":[],"position":1}},
            {"action":"edit","id":b,"fields":{"position":0}}
        ]}),
    )
    .await;
    assert_eq!(book["entryRules"], json!([shared]));
    assert_eq!(book["variations"][0]["id"], b);
    assert_eq!(book["variations"][1]["id"], a);
    book = edit_playbook(
        &origin,
        &token,
        &book,
        json!({"variations":[{"action":"archive","id":a}]}),
    )
    .await;
    let archived = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":a}),
    )
    .await;
    assert_eq!(
        archived["structuredContent"]["data"]["selectedVariation"]["edges"][0]["id"],
        labels[0]
    );
    book = edit_playbook(
        &origin,
        &token,
        &book,
        json!({"variations":[{"action":"restore","id":a}]}),
    )
    .await;
    let restored = tool(
        &origin,
        &token,
        "get_playbooks",
        json!({"mode":"detail","playbook_id":book["id"],"variation_id":a}),
    )
    .await;
    let restored = &restored["structuredContent"]["data"];
    assert_eq!(restored["assignable"], true);
    assert_eq!(restored["selectedVariation"]["entryRules"], json!([]));
    assert_eq!(restored["effective"]["entryRules"], json!([shared]));
    assert_eq!(restored["selectedVariation"]["name"], "Breakout");
    assert_eq!(restored["selectedVariation"]["position"], 1);
}
