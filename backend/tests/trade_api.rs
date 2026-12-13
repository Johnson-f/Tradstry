//! The trade engine through GraphQL, as a signed-in user.

use std::sync::Arc;

use async_graphql::{Request, Response, Variables};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::PgPool;

use tradstry::{
    auth::{
        AuthClaims,
        stytch::fake::FakeStytch,
        test_jwt::{self, PROJECT},
    },
    graphql::{RequestUser, build_schema},
    trades::notes::NoteDocument,
};

fn session(sub: &str) -> Value {
    let now = Utc::now().timestamp();
    json!({
        "iss": format!("stytch.com/{PROJECT}"), "sub": sub, "aud": [PROJECT],
        "iat": now, "nbf": now - 10, "exp": now + 300,
        "https://stytch.com/session": {"id": format!("session-{sub}"), "authentication_factors": []},
    })
}

fn connected_app(sub: &str) -> Value {
    let now = Utc::now().timestamp();
    json!({
        "iss": format!("stytch.com/{PROJECT}"), "sub": sub, "aud": [PROJECT],
        "iat": now, "exp": now + 300, "client_id": "mcp-client", "scope": "openid",
    })
}

async fn claims(token: &Value) -> AuthClaims {
    test_jwt::test_verifier()
        .verify(&test_jwt::sign(token))
        .await
        .unwrap()
}

async fn gql(pool: &PgPool, token: &Value, query: &str, variables: Value) -> Response {
    build_schema(
        pool.clone(),
        Arc::new(FakeStytch::default()),
        None,
        std::env::temp_dir(),
    )
    .execute(
        Request::new(query)
            .variables(Variables::from_json(variables))
            .data(claims(token).await)
            .data(RequestUser::default()),
    )
    .await
}

async fn data(pool: &PgPool, token: &Value, query: &str, variables: Value) -> Value {
    let response = gql(pool, token, query, variables).await;
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    response.data.into_json().unwrap()
}

fn code(response: &Response) -> Option<String> {
    let value = response.errors.first()?.extensions.as_ref()?.get("code")?;
    Some(value.to_string().trim_matches('"').to_owned())
}

async fn manual_workspace(pool: &PgPool, token: &Value) -> String {
    let created = data(
        pool,
        token,
        r#"mutation { createWorkspace(name: "Paper") { id } }"#,
        json!({}),
    )
    .await;
    created["createWorkspace"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

const ADD_FILL: &str = "mutation Add($w: ID!, $input: ManualFillInputObject!) { addManualFill(workspaceId: $w, input: $input) }";

fn fill(side: &str, quantity: &str, price: &str, at: &str) -> Value {
    json!({
        "instrument": {"assetClass": "STOCK", "symbol": "aapl"},
        "side": side, "quantity": quantity, "price": price, "fee": "1", "executedAt": at,
    })
}

const TRADES: &str = "query T($w: ID!) { trades(workspaceId: $w) { total items { id symbol direction status net fees avgEntry avgExit fillCount annotation { id version notes tags { id name } } rMultiple } } }";

const VOLUME: &str =
    "query($w: ID!) { tradingVolume(workspaceId: $w) { bought sold total capitalDeployed } }";

#[sqlx::test]
async fn volume_counts_each_execution_and_only_deploys_the_opening_part_of_a_flip(pool: PgPool) {
    let me = session("volume");
    let w = manual_workspace(&pool, &me).await;
    for (side, quantity, price, at) in [
        ("BUY", "10", "100", "2026-01-02T15:00:00Z"),
        ("SELL", "15", "110", "2026-01-02T16:00:00Z"),
        ("BUY", "2", "90", "2026-01-02T17:00:00Z"),
    ] {
        data(
            &pool,
            &me,
            ADD_FILL,
            json!({"w": w, "input": fill(side, quantity, price, at)}),
        )
        .await;
    }
    // Ten shares closed, five sold short, two covered. Three are still open.
    assert_eq!(
        data(&pool, &me, VOLUME, json!({"w": w})).await["tradingVolume"],
        json!({"bought":"1180.00","sold":"1650.00","total":"2830.00","capitalDeployed":"1550.00"})
    );
}

#[sqlx::test]
async fn applied_playbook_keeps_its_rules_and_counts_the_trade_once(pool: PgPool) {
    let me = session("playbook-owner");
    let w = manual_workspace(&pool, &me).await;
    let other = manual_workspace(&pool, &session("other")).await;
    let id = tradstry::db::new_id();
    let entry = tradstry::db::new_id();
    let exit = tradstry::db::new_id();
    let label = data(
        &pool,
        &me,
        r#"mutation { createJournalLabel(kind: EDGE, input:{name:"Volume"}) { id } }"#,
        json!({}),
    )
    .await["createJournalLabel"]["id"]
        .clone();
    let mut template = json!({"name":"Breakout","entryRules":[{"id":entry,"text":"Wait for close"}],"exitRules":[{"id":exit,"text":"Trail stop"}],"edgeIds":[label]});
    let create = "mutation($id:ID!, $input:PlaybookInput!) {createPlaybook(id:$id,input:$input){version edges{id}}}";
    let args = json!({"id":id,"input":template});
    let created = data(&pool, &me, create, args.clone()).await;
    assert_eq!(created["createPlaybook"]["edges"][0]["id"], label);
    let by_id = "query($id:ID!){playbook(id:$id){name}}";
    assert_eq!(
        code(&gql(&pool, &session("other"), by_id, json!({"id":id})).await).as_deref(),
        Some("NOT_FOUND")
    );
    for (side, price, at) in [
        ("BUY", "100", "2026-01-02T15:00:00Z"),
        ("SELL", "110", "2026-01-02T16:00:00Z"),
    ] {
        data(
            &pool,
            &me,
            ADD_FILL,
            json!({"w":w,"input":fill(side,"10",price,at)}),
        )
        .await;
    }
    let trade = data(&pool, &me, TRADES, json!({"w":w})).await["trades"]["items"][0]["id"].clone();
    let save = "mutation($w:ID!,$t:ID!,$v:Int,$c:PlaybookChange){saveTradeAnnotation(workspaceId:$w,tradeId:$t,expectedVersion:$v,input:{playbookChange:$c}){version edges{id} playbookReview{snapshot{entryRules{text}} overall{followed broken pending}}}}";
    let apply =
        json!({"w":w,"t":trade,"c":{"action":"APPLY","id":id,"version":1,"edgeIds":[label]}});
    let saved = data(&pool, &me, save, apply).await;
    assert_eq!(saved["saveTradeAnnotation"]["edges"], json!([{"id":label}]));
    template["entryRules"][0]["text"] = json!("New rule");
    let update = "mutation($id:ID!, $input:PlaybookInput!) {updatePlaybook(id:$id,expectedVersion:1,input:$input){version}}";
    data(&pool, &me, update, json!({"id":id,"input":template})).await;
    assert_eq!(
        code(&gql(&pool, &me, update, args).await).as_deref(),
        Some("CONFLICT")
    );
    let invalid = json!({"w":w,"t":trade,"v":1,"c":{"action":"ANSWER","id":id,"version":1,
        "answers":[{"ruleId":id,"state":"BROKEN"}]}});
    assert_eq!(
        code(&gql(&pool, &me, save, invalid).await).as_deref(),
        Some("INVALID_RULE")
    );
    let answer = json!({"w":w,"t":trade,"v":1,"c":{"action":"ANSWER","id":id,"version":1,"answers":[{"ruleId":entry,"state":"FOLLOWED"},{"ruleId":exit,"state":"BROKEN"}]}});
    data(&pool, &me, save, answer).await;
    let legacy = data(&pool, &me, save, json!({"w":w,"t":trade,"v":2})).await;
    let review = &legacy["saveTradeAnnotation"]["playbookReview"];
    assert_eq!(
        review["snapshot"]["entryRules"][0]["text"],
        "Wait for close"
    );
    assert_eq!(
        review["overall"],
        json!({"followed":1,"broken":1,"pending":0})
    );
    let report = "query($w:ID!,$id:ID!){playbookStats(workspaceId:$w){net closed overall{followed broken}} trades(workspaceId:$w, filter:{playbookId:$id}){total}}";
    let vars = json!({"w":w,"id":id});
    let stats = data(&pool, &me, report, vars.clone()).await;
    assert_eq!(
        stats["playbookStats"],
        json!([{"net":"98.00","closed":1,"overall":{"followed":1,"broken":1}}])
    );
    assert_eq!(stats["trades"]["total"], 1);
    assert!(
        !gql(&pool, &me, report, json!({"w":other,"id":id}))
            .await
            .errors
            .is_empty()
    );
    data(
        &pool,
        &me,
        save,
        json!({"w":w,"t":trade,"v":3,"c":{"action":"CLEAR","id":id}}),
    )
    .await;
    assert_eq!(
        data(&pool, &me, report, vars).await["playbookStats"],
        json!([])
    );
    // Both the template and its applied trade reference the same label during account deletion.
    data(
        &pool,
        &me,
        save,
        json!({"w":w,"t":trade,"v":4,"c":{"action":"APPLY","id":id,"version":2,"edgeIds":[label]}}),
    )
    .await;
    let owner: uuid::Uuid = sqlx::query_scalar("SELECT user_id FROM playbooks WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(tradstry::users::delete(&pool, owner).await.unwrap());
}

#[sqlx::test]
async fn manual_fills_become_trades_and_can_be_journaled(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": fill("BUY", "10", "100", "2026-01-02T15:00:00Z")}),
    )
    .await;
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": fill("SELL", "10", "110", "2026-01-05T15:00:00Z")}),
    )
    .await;

    let page = data(&pool, &me, TRADES, json!({"w": w})).await;
    let trade = &page["trades"]["items"][0];
    assert_eq!(page["trades"]["total"], 1);
    assert_eq!(trade["symbol"], "AAPL");
    assert_eq!(
        (trade["direction"].as_str(), trade["status"].as_str()),
        (Some("long"), Some("closed"))
    );
    assert_eq!(trade["net"], "98.00", "100 profit less 2 in fees");
    let trade_id = trade["id"].as_str().unwrap().to_owned();

    let label = |kind: &str, name: &str| json!({"kind": kind, "input": {"name": name}});
    const CREATE: &str = "mutation C($kind: JournalLabelKind!, $input: JournalLabelInput!) { createJournalLabel(kind: $kind, input: $input) { id kind name } }";
    let orb = data(&pool, &me, CREATE, label("EDGE", "Opening range breakout")).await["createJournalLabel"]["id"].clone();
    let breakout =
        data(&pool, &me, CREATE, label("TAG", "breakout")).await["createJournalLabel"]["id"]
            .clone();
    let clash = gql(&pool, &me, CREATE, label("TAG", "  Breakout ")).await;
    assert_eq!(code(&clash).as_deref(), Some("LABEL_EXISTS"));
    assert_eq!(
        clash.errors[0]
            .extensions
            .as_ref()
            .unwrap()
            .get("existingId")
            .unwrap()
            .to_string()
            .trim_matches('"'),
        breakout.as_str().unwrap(),
        "the clash names the label to use instead"
    );

    let save = "mutation S($w: ID!, $t: ID!, $v: Int, $input: TradeAnnotationInput!) {
        saveTradeAnnotation(workspaceId: $w, tradeId: $t, expectedVersion: $v, input: $input) {
            id version notes edges { id name kind } tags { name } initialStop
            behavior { conviction marketRegime plannedPreMarket revengeTrade brokeThirtyMinuteRule ruleAdherence } } }";
    let rich_note: Value =
        serde_json::from_str(include_str!("fixtures/rich_trade_note.json")).unwrap();
    let saved = data(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "input": {"notes": rich_note, "edgeIds": [orb], "tagIds": [breakout, breakout], "initialStop": "95"}}),
    )
    .await;
    let entry = &saved["saveTradeAnnotation"];
    assert_eq!(
        entry["edges"],
        json!([{"id": orb, "name": "Opening range breakout", "kind": "EDGE"}])
    );
    assert_eq!(
        entry["tags"],
        json!([{"name": "breakout"}]),
        "a repeated tag is kept once"
    );
    assert_eq!(entry["version"], 1);
    assert_eq!(entry["notes"], rich_note);
    let reloaded = data(&pool, &me, TRADES, json!({"w": w})).await;
    assert_eq!(
        reloaded["trades"]["items"][0]["annotation"]["notes"],
        rich_note
    );
    let old_format = gql(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "v": 1, "input": {"notes": "plain text"}}),
    )
    .await;
    assert_eq!(code(&old_format).as_deref(), Some("INVALID_NOTE"));

    let wrong_kind = gql(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "v": 1, "input": {"edgeIds": [breakout]}}),
    )
    .await;
    assert_eq!(code(&wrong_kind).as_deref(), Some("INVALID_LABEL"));

    let stale = gql(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "v": 7, "input": {"notes": NoteDocument::from("x").0}}),
    )
    .await;
    assert_eq!(code(&stale).as_deref(), Some("CONFLICT"));
    let again = gql(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "input": {"notes": NoteDocument::from("x").0}}),
    )
    .await;
    assert_eq!(
        code(&again).as_deref(),
        Some("CONFLICT"),
        "a second entry cannot be created over the first"
    );
    let out_of_range = gql(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "v": 1, "input": {"behavior": {"conviction": 6}}}),
    )
    .await;
    assert_eq!(code(&out_of_range).as_deref(), Some("INVALID_SCORE"));
    assert_eq!(
        entry["behavior"]["conviction"],
        json!(null),
        "nothing recorded yet"
    );
    let behavior = json!({"conviction": 4, "marketRegime": "TRENDING", "plannedPreMarket": true,
        "revengeTrade": false, "brokeThirtyMinuteRule": null, "ruleAdherence": 5});
    let updated = data(
        &pool,
        &me,
        save,
        json!({"w": w, "t": trade_id, "v": 1, "input": {"notes": NoteDocument::from("Better").0, "edgeIds": [orb], "initialStop": "95", "behavior": behavior}}),
    )
    .await;
    assert_eq!(updated["saveTradeAnnotation"]["version"], 2);
    assert_eq!(updated["saveTradeAnnotation"]["behavior"], behavior);
    assert_eq!(
        updated["saveTradeAnnotation"]["tags"],
        json!([]),
        "saving replaces the tags"
    );

    let page = data(&pool, &me, TRADES, json!({"w": w})).await;
    assert_eq!(
        page["trades"]["items"][0]["rMultiple"], "1.96",
        "98 over 5 × 10 risked"
    );

    let stats = data(
        &pool,
        &me,
        "query($w: ID) { tradeStats(workspaceId: $w) { trades wins net winRate averageWin averageWinPct averageLossPct } }",
        json!({"w": w}),
    )
    .await;
    assert_eq!(
        stats["tradeStats"],
        json!({"trades": 1, "wins": 1, "net": "98.00", "winRate": "1", "averageWin": "98.00", "averageWinPct": "9.80", "averageLossPct": null})
    );
    const BREAKDOWNS: &str = "query($w: ID) { tradeStats(workspaceId: $w) {
        bySession { key trades } rDistribution { key trades } byDiscipline { key trades }
        byPreviousTrade { key trades } tradesPerDay { key days trades } recoveryFactor
        behavior { recorded averageConviction byMarketRegime { key trades } byPlanned { key }
            byRevenge { key } byThirtyMinuteRule { key } byRuleAdherence { key } }
    } }";
    let breakdowns = data(&pool, &me, BREAKDOWNS, json!({"w": w})).await["tradeStats"].clone();
    assert_eq!(
        breakdowns["bySession"],
        json!([{"key": "First hour", "trades": 1}]),
        "opened at 10:00 in New York"
    );
    assert_eq!(
        breakdowns["rDistribution"][4],
        json!({"key": "1R to 2R", "trades": 1}),
        "1.96R"
    );
    assert_eq!(
        breakdowns["byDiscipline"],
        json!([{"key": "No mistakes", "trades": 1}, {"key": "With mistakes", "trades": 0}])
    );
    assert_eq!(
        breakdowns["byPreviousTrade"],
        json!([{"key": "First trade of the day", "trades": 1}])
    );
    assert_eq!(
        breakdowns["tradesPerDay"],
        json!([{"key": "1 trade", "days": 1, "trades": 1}])
    );
    assert_eq!(breakdowns["recoveryFactor"], json!(null), "no drawdown yet");
    assert_eq!(
        breakdowns["behavior"],
        json!({"recorded": 1, "averageConviction": "4", "byMarketRegime": [{"key": "Trending", "trades": 1}],
            "byPlanned": [{"key": "Planned pre-market"}], "byRevenge": [{"key": "Not a revenge trade"}],
            "byThirtyMinuteRule": [], "byRuleAdherence": [{"key": "5/5"}]})
    );
}

#[sqlx::test]
async fn bad_fills_and_other_peoples_workspaces_are_refused(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;
    let future = (Utc::now() + chrono::Duration::days(2)).to_rfc3339();
    let response = gql(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": fill("BUY", "10", "100", &future)}),
    )
    .await;
    assert_eq!(code(&response).as_deref(), Some("FUTURE_FILL"));
    let response = gql(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": fill("BUY", "0", "100", "2026-01-02T15:00:00Z")}),
    )
    .await;
    assert_eq!(code(&response).as_deref(), Some("INVALID_QUANTITY"));

    let stranger = session("user-2");
    let response = gql(&pool, &stranger, TRADES, json!({"w": w})).await;
    assert_eq!(code(&response).as_deref(), Some("NOT_FOUND"));
    let response = gql(
        &pool,
        &stranger,
        ADD_FILL,
        json!({"w": w, "input": fill("BUY", "1", "1", "2026-01-02T15:00:00Z")}),
    )
    .await;
    assert_eq!(code(&response).as_deref(), Some("NOT_FOUND"));

    let app = connected_app("user-1");
    let response = gql(
        &pool,
        &app,
        ADD_FILL,
        json!({"w": w, "input": fill("BUY", "1", "1", "2026-01-02T15:00:00Z")}),
    )
    .await;
    assert_eq!(code(&response).as_deref(), Some("SESSION_REQUIRED"));
}

#[sqlx::test]
async fn decisions_preview_apply_and_undo(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;
    for (side, quantity, price, at) in [
        ("BUY", "10", "10", "2026-01-02T15:00:00Z"),
        ("SELL", "10", "11", "2026-01-02T16:00:00Z"),
        ("BUY", "10", "12", "2026-01-02T17:00:00Z"),
        ("SELL", "10", "13", "2026-01-02T18:00:00Z"),
    ] {
        data(
            &pool,
            &me,
            ADD_FILL,
            json!({"w": w, "input": fill(side, quantity, price, at)}),
        )
        .await;
    }
    let page = data(&pool, &me, TRADES, json!({"w": w})).await;
    let ids: Vec<Value> = page["trades"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].clone())
        .collect();
    assert_eq!(ids.len(), 2);

    let decision = json!({"kind": "merge", "tradeIds": ids});
    let preview = data(
        &pool,
        &me,
        "mutation P($w: ID!, $d: TradeDecisionInput!) { previewTradeDecision(workspaceId: $w, decision: $d) { status trades { net fillCount } } }",
        json!({"w": w, "d": decision}),
    )
    .await;
    assert_eq!(preview["previewTradeDecision"]["status"], "applied");
    assert_eq!(preview["previewTradeDecision"]["trades"][0]["net"], "16.00");
    assert_eq!(
        data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["total"],
        2,
        "a preview saves nothing"
    );

    let applied = data(
        &pool,
        &me,
        "mutation A($w: ID!, $d: TradeDecisionInput!) { applyTradeDecision(workspaceId: $w, decision: $d) { decisionId tradeIds } }",
        json!({"w": w, "d": decision}),
    )
    .await;
    assert_eq!(
        data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["total"],
        1
    );

    let refused = gql(
        &pool,
        &me,
        "mutation A($w: ID!, $d: TradeDecisionInput!) { applyTradeDecision(workspaceId: $w, decision: $d) { decisionId } }",
        json!({"w": w, "d": decision}),
    )
    .await;
    assert_eq!(code(&refused).as_deref(), Some("DECISION_REJECTED"));

    let attention = data(
        &pool,
        &me,
        "query($w: ID!) { tradeAttention(workspaceId: $w) { decisions { id status } } }",
        json!({"w": w}),
    )
    .await;
    assert_eq!(
        attention["tradeAttention"]["decisions"][0]["status"],
        "applied"
    );

    data(
        &pool,
        &me,
        "mutation U($id: ID!) { undoTradeDecision(id: $id) }",
        json!({"id": applied["applyTradeDecision"]["decisionId"]}),
    )
    .await;
    assert_eq!(
        data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["total"],
        2
    );
}

#[sqlx::test]
async fn opening_positions_fill_in_missing_history(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;
    let mut sale = fill("SELL", "10", "15", "2026-02-01T15:00:00Z");
    sale["intent"] = json!("CLOSE");
    data(&pool, &me, ADD_FILL, json!({"w": w, "input": sale})).await;
    assert_eq!(
        data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["items"][0]["status"],
        "incomplete"
    );

    data(
        &pool,
        &me,
        "mutation O($w: ID!, $input: OpeningPositionInput!) { setOpeningPosition(workspaceId: $w, input: $input) }",
        json!({"w": w, "input": {
            "instrument": {"assetClass": "STOCK", "symbol": "AAPL"}, "quantity": "10", "costPerUnit": "12",
            "acquiredAt": "2025-01-01T00:00:00Z", "asOf": "2026-01-01T00:00:00Z",
        }}),
    )
    .await;
    let trade = data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["items"][0].clone();
    assert_eq!(
        (trade["status"].as_str(), trade["net"].as_str()),
        (Some("closed"), Some("29.00"))
    );

    let tax = data(&pool, &me, "{ taxReport(year: 2026) { year longTerm { gain } shortTerm { gain } rows { term code } } }", json!({})).await;
    assert_eq!(
        data(&pool, &me, VOLUME, json!({"w": w})).await["tradingVolume"]["total"],
        "150.00",
        "the opening balance was not a purchase"
    );
    assert_eq!(
        tax["taxReport"]["longTerm"]["gain"], "29.00",
        "held since 2025, net of the sale fee"
    );
    assert_eq!(tax["taxReport"]["rows"][0]["term"], "long");
}

#[sqlx::test]
async fn options_carry_their_contract_details(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;
    let option = |side: &str, price: &str, at: &str| {
        json!({
            "instrument": {"assetClass": "OPTION", "symbol": "IONQ", "expiry": "2026-05-08", "right": "PUT", "strike": "37"},
            "side": side, "quantity": "1", "price": price, "executedAt": at,
        })
    };
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": option("BUY", "1.68", "2026-04-29T15:00:00Z")}),
    )
    .await;
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": option("SELL", "0.89", "2026-04-30T14:00:00Z")}),
    )
    .await;
    let page = data(
        &pool,
        &me,
        "query T($w: ID!) { trades(workspaceId: $w) { items { symbol underlying net option { right strike multiplier expiry } } } }",
        json!({"w": w}),
    )
    .await;
    let trade = &page["trades"]["items"][0];
    assert_eq!(trade["underlying"], "IONQ");
    assert_eq!(trade["net"], "-79.00");
    assert_eq!(
        data(&pool, &me, VOLUME, json!({"w": w})).await["tradingVolume"]["total"],
        "257.00",
        "option premiums include the contract multiplier"
    );
    assert_eq!(
        trade["option"],
        json!({"right": "put", "strike": "37", "multiplier": "100", "expiry": "2026-05-08"})
    );
}

#[sqlx::test]
async fn settings_round_trip(pool: PgPool) {
    let me = session("user-1");
    const READ: &str =
        "{ settings { defaultRisk breakevenBand timeZone weekStart defaultPeriod } }";
    let defaults = data(&pool, &me, READ, json!({})).await;
    assert_eq!(
        defaults["settings"],
        json!({"defaultRisk": null, "breakevenBand": "0", "timeZone": "LOCAL", "weekStart": "SUNDAY", "defaultPeriod": "1m"})
    );

    const UPDATE: &str = "mutation U($input: UserSettingsInput!) { updateSettings(input: $input) {
        defaultRisk breakevenBand timeZone weekStart defaultPeriod } }";
    let input = json!({"defaultRisk": "50", "breakevenBand": "1", "timeZone": "MARKET", "weekStart": "MONDAY", "defaultPeriod": "ytd"});
    let saved = data(&pool, &me, UPDATE, json!({"input": input})).await;
    assert_eq!(saved["updateSettings"], input);
    assert_eq!(data(&pool, &me, READ, json!({})).await["settings"], input);

    let bad = gql(
        &pool,
        &me,
        UPDATE,
        json!({"input": {"defaultRisk": "-5", "breakevenBand": "0", "timeZone": "MARKET", "weekStart": "SUNDAY", "defaultPeriod": "1m"}}),
    )
    .await;
    assert_eq!(code(&bad).as_deref(), Some("INVALID_RISK"));
}

#[sqlx::test]
async fn plans_size_link_skip_and_count(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;

    const RULE: &str = "mutation R($w: ID!, $input: PlanningRuleInput!) { savePlanningRule(workspaceId: $w, input: $input) {
        balance source linked riskPercent maxStopPercent } }";
    let rule = data(&pool, &me, RULE, json!({"w": w, "input": {"manualBalance": "25000", "riskPercent": "1", "maxStopPercent": "8"}})).await;
    assert_eq!(
        rule["savePlanningRule"],
        json!({"balance": "25000", "source": "MANUAL", "linked": false, "riskPercent": "1", "maxStopPercent": "8"})
    );
    let negative = gql(
        &pool,
        &me,
        RULE,
        json!({"w": w, "input": {"manualBalance": "-5"}}),
    )
    .await;
    assert_eq!(code(&negative).as_deref(), Some("INVALID_BALANCE"));
    let too_much = gql(
        &pool,
        &me,
        RULE,
        json!({"w": w, "input": {"riskPercent": "150"}}),
    )
    .await;
    assert_eq!(code(&too_much).as_deref(), Some("INVALID_RISK"));

    const CREATE: &str = "mutation C($w: ID!, $input: TradePlanInput!) { createTradePlan(workspaceId: $w, input: $input) {
        id symbol quantity actualRisk cost status tradeId } }";
    let plan = |entry: &str, stop: &str| {
        json!({"w": w, "input": {"assetClass": "STOCK", "symbol": " aapl ", "direction": "LONG",
            "tranches": [{"percent": "100", "entry": entry}], "stop": stop, "target": "110", "risk": "200"}})
    };
    let created = data(&pool, &me, CREATE, plan("100", "95")).await["createTradePlan"].clone();
    assert_eq!(
        (
            &created["symbol"],
            &created["quantity"],
            &created["actualRisk"],
            &created["cost"],
            &created["status"]
        ),
        (
            &json!("AAPL"),
            &json!("40"),
            &json!("200.00"),
            &json!("4000.00"),
            &json!("OPEN")
        )
    );
    let bad_stop = gql(&pool, &me, CREATE, plan("100", "105")).await;
    let ladder = data(
        &pool,
        &me,
        "mutation C($w: ID!, $input: TradePlanInput!) { createTradePlan(workspaceId: $w, input: $input) {
            entry quantity roundUp tranches { percent entry quantity risk } } }",
        json!({"w": w, "input": {"assetClass": "STOCK", "symbol": "msft", "direction": "LONG", "stop": "95",
            "risk": "200", "roundUp": true, "tranches": [{"percent": "50", "entry": "100"}, {"percent": "50", "entry": "98"}]}}),
    )
    .await;
    assert_eq!(
        ladder["createTradePlan"],
        json!({"entry": "98.7407", "quantity": "54", "roundUp": true, "tranches": [
            {"percent": "50", "entry": "100", "quantity": "20", "risk": "100.00"},
            {"percent": "50", "entry": "98", "quantity": "34", "risk": "102.00"}]})
    );
    assert_eq!(code(&bad_stop).as_deref(), Some("INVALID_STOP"));
    let spare = data(&pool, &me, CREATE, plan("100", "98")).await["createTradePlan"]["id"].clone();

    for (side, at) in [
        ("BUY", "2026-01-02T15:00:00Z"),
        ("SELL", "2026-01-05T15:00:00Z"),
    ] {
        data(&pool, &me, ADD_FILL, json!({"w": w, "input": fill(side, "40", if side == "BUY" { "100" } else { "104" }, at)})).await;
    }
    let trade_id =
        data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["items"][0]["id"].clone();

    const LINK: &str =
        "mutation L($id: ID!, $t: ID!) { linkTradePlan(id: $id, tradeId: $t) { status tradeId } }";
    let linked = data(
        &pool,
        &me,
        LINK,
        json!({"id": created["id"], "t": trade_id}),
    )
    .await;
    assert_eq!(
        linked["linkTradePlan"],
        json!({"status": "LINKED", "tradeId": trade_id})
    );
    let twice = gql(&pool, &me, LINK, json!({"id": spare, "t": trade_id})).await;
    assert_eq!(
        code(&twice).as_deref(),
        Some("PLAN_EXISTS"),
        "a trade carries one plan"
    );
    let edit_linked = gql(
        &pool,
        &me,
        "mutation U($id: ID!, $input: TradePlanInput!) { updateTradePlan(id: $id, input: $input) { id } }",
        json!({"id": created["id"], "input": plan("100", "95")["input"]}),
    )
    .await;
    assert_eq!(code(&edit_linked).as_deref(), Some("PLAN_LINKED"));

    sqlx::query("UPDATE trade_plans SET trade_id = 'vanished' WHERE id = $1::uuid")
        .bind(created["id"].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let other = fill("BUY", "1", "50", "2026-01-03T15:00:00Z");
    data(&pool, &me, ADD_FILL, json!({"w": w, "input": {"instrument": {"assetClass": "STOCK", "symbol": "msft"}, "side": "BUY",
        "quantity": "1", "price": "50", "fee": "0", "executedAt": other["executedAt"]}})).await;
    const PLANS: &str = "query P($w: ID!) { tradePlans(workspaceId: $w) { id status tradeId } }";
    let plans = data(&pool, &me, PLANS, json!({"w": w})).await["tradePlans"].clone();
    let aapl = data(&pool, &me, TRADES, json!({"w": w})).await["trades"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["symbol"] == "AAPL")
        .unwrap()["id"]
        .clone();
    assert!(
        plans
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["tradeId"] == aapl && p["status"] == "LINKED"),
        "the link survives a rebuild"
    );

    data(
        &pool,
        &me,
        "mutation S($id: ID!) { skipTradePlan(id: $id, skipped: true) { status } }",
        json!({"id": spare}),
    )
    .await;
    let stats = data(
        &pool,
        &me,
        "query($w: ID) { tradeStats(workspaceId: $w) { plans { fromPlan skipped byPlan { key trades } } } }",
        json!({"w": w}),
    )
    .await;
    assert_eq!(
        stats["tradeStats"]["plans"],
        json!({"fromPlan": 1, "skipped": 1, "byPlan": [{"key": "From a plan", "trades": 1}]})
    );

    let unlinked = data(
        &pool,
        &me,
        "mutation U($id: ID!) { unlinkTradePlan(id: $id) { status tradeId } }",
        json!({"id": created["id"]}),
    )
    .await;
    assert_eq!(
        unlinked["unlinkTradePlan"],
        json!({"status": "OPEN", "tradeId": null})
    );
    data(
        &pool,
        &me,
        "mutation D($id: ID!) { deleteTradePlan(id: $id) }",
        json!({"id": created["id"]}),
    )
    .await;

    let stranger = session("user-2");
    let hidden = gql(&pool, &stranger, PLANS, json!({"w": w})).await;
    assert_eq!(code(&hidden).as_deref(), Some("NOT_FOUND"));
    let not_theirs = gql(&pool, &stranger, LINK, json!({"id": spare, "t": trade_id})).await;
    assert_eq!(code(&not_theirs).as_deref(), Some("NOT_FOUND"));
}

#[sqlx::test]
async fn writes_announce_one_change_per_workspace_not_per_row(pool: PgPool) {
    let me = session("user-1");
    let w = manual_workspace(&pool, &me).await;
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool)
        .await
        .unwrap();
    // Test databases keep the default `public` schema.
    listener
        .listen(&tradstry::realtime::channel("public"))
        .await
        .unwrap();

    for day in 2..12 {
        data(
            &pool,
            &me,
            ADD_FILL,
            json!({"w": w, "input": fill("BUY", "1", "100", &format!("2026-01-{day:02}T15:00:00Z"))}),
        )
        .await;
    }
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w": w, "input": fill("SELL", "10", "110", "2026-01-20T15:00:00Z")}),
    )
    .await;

    let mut payloads = Vec::new();
    while let Ok(Ok(Some(notification))) =
        tokio::time::timeout(std::time::Duration::from_millis(300), listener.try_recv()).await
    {
        payloads.push(serde_json::from_str::<Value>(notification.payload()).unwrap());
    }
    let user = payloads[0]["u"].clone();
    assert!(payloads.iter().all(|p| p["u"] == user));
    assert!(
        payloads.contains(&json!({"u": user, "w": w, "t": "trades"})),
        "{payloads:?}"
    );
    assert!(
        payloads.len() <= 11 * 4,
        "a few messages per write, not one per row: {}",
        payloads.len()
    );
}
#[sqlx::test]
async fn variations_apply_only_selected_rules_and_preserve_independent_labels(pool: PgPool) {
    let me = session("variations");
    let w = manual_workspace(&pool, &me).await;
    let mut edges = Vec::new();
    for name in ["Volume", "Strength", "Independent", "High volume"] {
        edges.push(
            data(
                &pool,
                &me,
                "mutation($n:String!){createJournalLabel(kind:EDGE,input:{name:$n}){id}}",
                json!({"n":name}),
            )
            .await["createJournalLabel"]["id"]
                .clone(),
        );
    }
    let book = tradstry::db::new_id();
    let mut tactics = Vec::new();
    for name in ["Retest", "Higher low"] {
        tactics.push(
            data(
                &pool,
                &me,
                "mutation($n:String!){createJournalLabel(kind:ENTRY_TACTIC,input:{name:$n}){id}}",
                json!({"n":name}),
            )
            .await["createJournalLabel"]["id"]
                .clone(),
        );
    }
    let breakout = tradstry::db::new_id();
    let pullback = tradstry::db::new_id();
    let rule = |text: &str| json!({"id":tradstry::db::new_id(),"text":text});
    let input = json!({
        "name":"Opening range","entryRules":[rule("Shared one"),rule("Shared two")],"exitRules":[rule("Shared exit")],
        "variations":[
            {"id":breakout,"create":true,"name":"Breakout","edgeIds":[edges[0]],"entryRules":[rule("Breakout only")]},
            {"id":pullback,"create":true,"name":"Pullback","edgeIds":[edges[1],edges[3]],"entryTacticIds":tactics,"entryRules":[rule("Pullback one"),rule("Pullback two")]}
        ]
    });
    let created=data(&pool,&me,"mutation($id:ID!,$i:PlaybookInput!){createPlaybook(id:$id,input:$i){version variations{id name}}}",json!({"id":book,"i":input})).await;
    assert_eq!(
        created["createPlaybook"]["variations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w":w,"input":fill("BUY","10","100","2026-01-02T15:00:00Z")}),
    )
    .await;
    let trade = data(&pool, &me, TRADES, json!({"w":w})).await["trades"]["items"][0]["id"].clone();
    let save = "mutation($w:ID!,$t:ID!,$v:Int,$i:TradeAnnotationInput!){saveTradeAnnotation(workspaceId:$w,tradeId:$t,expectedVersion:$v,input:$i){version notes edges{id} entryTactics{id} initialStop playbook{variation{id name}} playbookReview{snapshot{entryRules{id text} exitRules{id text} sharedEntryRuleIds} overall{total pending followed}}}}";
    data(&pool,&me,save,json!({"w":w,"t":trade,"i":{"edgeIds":[edges[2]],"notes":NoteDocument::from("Keep my note").0,"initialStop":"95"}})).await;
    let preview = "query($w:ID!,$t:ID!,$c:PlaybookChange!){playbookAssignmentPreview(workspaceId:$w,tradeId:$t,expectedVersion:1,change:$c){snapshot{entryRules{text} exitRules{text} variation{name}} addedLabels{name} removedLabels{name} answersToClear}}";
    let choice = json!({"action":"APPLY","id":book,"version":1,"variationId":pullback,"edgeIds":[edges[1],edges[3]],"entryTacticIds":tactics});
    let shown = data(&pool, &me, preview, json!({"w":w,"t":trade,"c":choice})).await;
    assert_eq!(
        shown["playbookAssignmentPreview"]["snapshot"]["entryRules"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let missing=gql(&pool,&me,save,json!({"w":w,"t":trade,"v":1,"i":{"playbookChange":{"action":"APPLY","id":book,"version":1}}})).await;
    assert_eq!(code(&missing).as_deref(), Some("VARIATION_REQUIRED"));
    let saved=data(&pool,&me,save,json!({"w":w,"t":trade,"v":1,"i":{"edgeIds":[edges[2]],"notes":NoteDocument::from("Keep my note").0,"initialStop":"95","playbookChange":choice}})).await;
    let row = &saved["saveTradeAnnotation"];
    assert_eq!(row["version"], 2);
    assert_eq!(row["playbook"]["variation"]["id"], pullback.to_string());
    assert_eq!(row["playbookReview"]["overall"]["total"], 5);
    assert_eq!(row["playbookReview"]["overall"]["pending"], 5);
    assert_eq!(row["edges"].as_array().unwrap().len(), 3);
    assert_eq!(row["entryTactics"].as_array().unwrap().len(), 2);
    let other = json!({"action":"APPLY","id":book,"version":1,"variationId":breakout,"edgeIds":[edges[0]],"entryTacticIds":[]});
    let switched=data(&pool,&me,save,json!({"w":w,"t":trade,"v":2,"i":{"edgeIds":[edges[1],edges[2],edges[3]],"entryTacticIds":tactics,"notes":NoteDocument::from("Keep my note").0,"initialStop":"95","playbookChange":other}})).await;
    let row = &switched["saveTradeAnnotation"];
    assert!(
        row["edges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["id"] != edges[1])
    );
    assert!(
        row["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["id"] == edges[2])
    );
    assert_eq!(row["initialStop"], "95");
    assert_eq!(row["playbookReview"]["overall"]["total"], 4);
    assert_eq!(row["entryTactics"], json!([]));
}
#[sqlx::test]
async fn variations_keep_legacy_history_and_reconcile_performance_and_label_merges(pool: PgPool) {
    let me = session("variation-history");
    let w = manual_workspace(&pool, &me).await;
    let id = tradstry::db::new_id();
    let edge = data(
        &pool,
        &me,
        "mutation{createJournalLabel(kind:EDGE,input:{name:\"Volume\"}){id}}",
        json!({}),
    )
    .await["createJournalLabel"]["id"]
        .clone();
    let independent = data(
        &pool,
        &me,
        "mutation{createJournalLabel(kind:EDGE,input:{name:\"Independent\"}){id}}",
        json!({}),
    )
    .await["createJournalLabel"]["id"]
        .clone();
    let rule = tradstry::db::new_id();
    let base =
        json!({"name":"Range","edgeIds":[edge],"entryRules":[{"id":rule,"text":"Shared rule"}]});
    data(
        &pool,
        &me,
        "mutation($id:ID!,$i:PlaybookInput!){createPlaybook(id:$id,input:$i){id}}",
        json!({"id":id,"i":base}),
    )
    .await;
    for (i, exit) in [(2, "110"), (3, "95"), (4, "105")] {
        for (side, price, hour) in [("BUY", "100", 15), ("SELL", exit, 16)] {
            data(&pool,&me,ADD_FILL,json!({"w":w,"input":fill(side,"1",price,&format!("2026-01-{i:02}T{hour}:00:00Z"))})).await;
        }
    }
    let trades = data(&pool, &me, TRADES, json!({"w":w})).await;
    let ts = trades["trades"]["items"].as_array().unwrap();
    let save = "mutation($w:ID!,$t:ID!,$v:Int,$i:TradeAnnotationInput!){saveTradeAnnotation(workspaceId:$w,tradeId:$t,expectedVersion:$v,input:$i){version edges{id} playbookReview{snapshot{entryRules{id text} variation{id}} overall{followed pending}}}}";
    data(&pool,&me,save,json!({"w":w,"t":ts[0]["id"],"i":{"playbookChange":{"action":"APPLY","id":id,"version":1,"edgeIds":[edge]}}})).await;
    sqlx::query("UPDATE trade_annotations SET playbook_added_labels=NULL,playbook_snapshot=playbook_snapshot-'format_version'-'variation'-'variations'-'shared_entry_rule_ids'-'shared_exit_rule_ids' WHERE trade_id=$1")
        .bind(ts[0]["id"].as_str().unwrap()).execute(&pool).await.unwrap();
    let original: Value =
        sqlx::query_scalar("SELECT playbook_snapshot FROM trade_annotations WHERE trade_id=$1")
            .bind(ts[0]["id"].as_str().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    let a = tradstry::db::new_id();
    let b = tradstry::db::new_id();
    let update = "mutation($id:ID!,$v:Int!,$i:PlaybookInput!){updatePlaybook(id:$id,expectedVersion:$v,input:$i){version variations{id archived}}}";
    let conversion = json!({"name":"Range","entryRules":[{"id":rule,"text":"Shared rule"}],"variations":[
        {"id":a,"create":true,"name":"Breakout","edgeIds":[edge]},
        {"id":b,"create":true,"name":"Pullback","edgeIds":[independent]}
    ]});
    data(&pool, &me, update, json!({"id":id,"v":1,"i":conversion})).await;
    let unchanged: Value =
        sqlx::query_scalar("SELECT playbook_snapshot FROM trade_annotations WHERE trade_id=$1")
            .bind(ts[0]["id"].as_str().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        original, unchanged,
        "conversion must not rewrite saved history"
    );
    for (t, variation, label) in [(&ts[1], a, &edge), (&ts[2], b, &independent)] {
        data(&pool,&me,save,json!({"w":w,"t":t["id"],"i":{"edgeIds":[independent],"playbookChange":{"action":"APPLY","id":id,"version":2,"variationId":variation,"edgeIds":[label]}}})).await;
        data(&pool,&me,save,json!({"w":w,"t":t["id"],"v":1,"i":{"edgeIds":[independent,label],"playbookChange":{"action":"ANSWER","id":id,"version":2,"answers":[{"ruleId":rule,"state":"FOLLOWED"}]}}})).await;
    }
    let report = "query($w:ID!){playbookStats(workspaceId:$w){closed net variations{variationId name performance{closed net} overall{followed}}}}";
    let stats = data(&pool, &me, report, json!({"w":w})).await;
    let row = &stats["playbookStats"][0];
    assert_eq!(row["closed"], 3);
    assert_eq!(row["net"], "4.00");
    assert_eq!(row["variations"].as_array().unwrap().len(), 3);
    assert_eq!(
        row["variations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["performance"]["closed"].as_i64().unwrap())
            .sum::<i64>(),
        3
    );

    // Both defaults and provenance move, but a pre-existing merge target stays independent.
    let merged = data(
        &pool,
        &me,
        "mutation($a:ID!,$b:ID!){mergeJournalLabels(fromId:$a,intoId:$b){playbookCount}}",
        json!({"a":edge,"b":independent}),
    )
    .await;
    assert_eq!(merged["mergeJournalLabels"]["playbookCount"], 1);
    let current: i32 =
        sqlx::query_scalar("SELECT record_version FROM trade_annotations WHERE trade_id=$1")
            .bind(ts[1]["id"].as_str().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    let cleared=data(&pool,&me,save,json!({"w":w,"t":ts[1]["id"],"v":current,"i":{"edgeIds":[independent],"playbookChange":{"action":"CLEAR","id":id}}})).await;
    assert_eq!(
        cleared["saveTradeAnnotation"]["edges"],
        json!([{"id":independent}])
    );

    let old_writer=sqlx::query("UPDATE trade_annotations SET playbook_id=$2,playbook_snapshot=$3,playbook_answers='{}' WHERE trade_id=$1")
        .bind(ts[1]["id"].as_str().unwrap()).bind(id).bind(&original).execute(&pool).await;
    assert!(
        old_writer.is_err(),
        "old writers must not apply only shared rules after conversion"
    );

    // An old client can still update an existing legacy review without replacing its snapshot.
    let v: i32 =
        sqlx::query_scalar("SELECT record_version FROM trade_annotations WHERE trade_id=$1")
            .bind(ts[0]["id"].as_str().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    data(&pool,&me,save,json!({"w":w,"t":ts[0]["id"],"v":v,"i":{"playbookChange":{"action":"ANSWER","id":id,"version":1,"answers":[{"ruleId":rule,"state":"BROKEN"}]}}})).await;
    let forbidden = gql(
        &pool,
        &session("foreign-variation"),
        "query($id:ID!){playbook(id:$id){variations{id}}}",
        json!({"id":id}),
    )
    .await;
    assert_eq!(code(&forbidden).as_deref(), Some("NOT_FOUND"));
}
#[sqlx::test]
async fn variation_catalog_edits_are_atomic_and_keep_archived_choices(pool: PgPool) {
    let me = session("variation-catalog");
    let w = manual_workspace(&pool, &me).await;
    let id = tradstry::db::new_id();
    let rule = json!({"id":tradstry::db::new_id(),"text":"Shared rule"});
    let edge = data(
        &pool,
        &me,
        "mutation{createJournalLabel(kind:EDGE,input:{name:\"Volume\"}){id}}",
        json!({}),
    )
    .await["createJournalLabel"]["id"]
        .clone();
    let base = json!({"name":"Range","entryRules":[rule],"edgeIds":[edge]});
    let create = "mutation($id:ID!,$i:PlaybookInput!){createPlaybook(id:$id,input:$i){version}}";
    let edit = "mutation($id:ID!,$v:Int!,$i:PlaybookInput!){updatePlaybook(id:$id,expectedVersion:$v,input:$i){version variations{id name archived position}}}";
    let read = "query($id:ID!){playbook(id:$id){version edges{id} variations{id archived}}}";
    data(&pool, &me, create, json!({"id":id,"i":base})).await;
    let a = tradstry::db::new_id();
    let b = tradstry::db::new_id();
    let input = json!({"name":"Range","entryRules":[rule],"variations":[
        {"id":a,"create":true,"name":"Breakout","edgeIds":[edge]},
        {"id":b,"create":true,"name":"Pullback"}
    ]});
    let mut bad = input.clone();
    bad["variations"][1]["entryRules"] = json!([rule]);
    let rejected = gql(&pool, &me, edit, json!({"id":id,"v":1,"i":bad})).await;
    assert_eq!(
        code(&rejected).as_deref(),
        Some("INVALID_RULE"),
        "{:?}",
        rejected.errors
    );
    let before = data(&pool, &me, read, json!({"id":id})).await;
    assert_eq!(before["playbook"]["version"], 1);
    assert_eq!(before["playbook"]["edges"], json!([{"id":edge}]));
    assert_eq!(before["playbook"]["variations"], json!([]));
    let (one, two) = tokio::join!(
        gql(&pool, &me, edit, json!({"id":id,"v":1,"i":input})),
        gql(&pool, &me, edit, json!({"id":id,"v":1,"i":input}))
    );
    assert_eq!(
        [one.errors.is_empty(), two.errors.is_empty()]
            .into_iter()
            .filter(|x| *x)
            .count(),
        1
    );
    assert!([code(&one), code(&two)].contains(&Some("CONFLICT".into())));
    let patch = json!({"name":"Range","entryRules":[rule],"variations":[{"id":a,"name":"Breakout","archived":true,"edgeIds":[edge]}]});
    let archived = data(&pool, &me, edit, json!({"id":id,"v":2,"i":patch})).await;
    assert_eq!(
        archived["updatePlaybook"]["variations"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "omission preserves Pullback"
    );
    data(
        &pool,
        &me,
        ADD_FILL,
        json!({"w":w,"input":fill("BUY","1","100","2026-01-02T15:00:00Z")}),
    )
    .await;
    let t = data(&pool, &me, TRADES, json!({"w":w})).await["trades"]["items"][0]["id"].clone();
    let apply = "mutation($w:ID!,$t:ID!,$v:Int,$c:PlaybookChange!){saveTradeAnnotation(workspaceId:$w,tradeId:$t,expectedVersion:$v,input:{playbookChange:$c}){playbook{variation{id}}}}";
    for choice in [a, tradstry::db::new_id()] {
        let no = gql(
            &pool,
            &me,
            apply,
            json!({"w":w,"t":t,"c":{"action":"APPLY","id":id,"version":3,"variationId":choice}}),
        )
        .await;
        assert_eq!(code(&no).as_deref(), Some("INVALID_VARIATION"));
    }
    let sole=data(&pool,&me,apply,json!({"w":w,"t":t,"c":{"action":"APPLY","id":id,"version":3,"edgeIds":[],"entryTacticIds":[]}})).await;
    assert_eq!(
        sole["saveTradeAnnotation"]["playbook"]["variation"]["id"],
        b.to_string()
    );
    let mut restore = patch.clone();
    restore["variations"][0]["archived"] = json!(false);
    restore["variations"][0]["position"] = json!(5);
    data(&pool, &me, edit, json!({"id":id,"v":3,"i":restore})).await;
    let mut duplicate = restore.clone();
    duplicate["variations"][0]["name"] = json!("pullback");
    assert_eq!(
        code(&gql(&pool, &me, edit, json!({"id":id,"v":4,"i":duplicate})).await).as_deref(),
        Some("INVALID_VARIATION")
    );
    let mut excessive = restore.clone();
    excessive["entryRules"] = json!(
        (0..50)
            .map(|n| json!({"id":tradstry::db::new_id(),"text":format!("Shared {n}")}))
            .collect::<Vec<_>>()
    );
    excessive["variations"][0]["entryRules"] =
        json!([{"id":tradstry::db::new_id(),"text":"One too many"}]);
    assert_eq!(
        code(&gql(&pool, &me, edit, json!({"id":id,"v":4,"i":excessive})).await).as_deref(),
        Some("INVALID_VARIATION")
    );
    let all_archived = json!({"name":"Range","entryRules":[rule],"variations":[
        {"id":a,"name":"Breakout","archived":true,"edgeIds":[edge]},
        {"id":b,"name":"Pullback","archived":true}
    ]});
    data(&pool, &me, edit, json!({"id":id,"v":4,"i":all_archived})).await;
    let missing = gql(
        &pool,
        &me,
        apply,
        json!({"w":w,"t":t,"v":1,"c":{"action":"APPLY","id":id,"version":5}}),
    )
    .await;
    assert_eq!(code(&missing).as_deref(), Some("VARIATION_REQUIRED"));
    let user: uuid::Uuid = sqlx::query_scalar("SELECT user_id FROM playbooks WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM workspaces WHERE id=$1::text::uuid")
        .bind(w)
        .execute(&pool)
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM playbook_variations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2, "workspace deletion keeps user-wide definitions");
    sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM playbook_variation_labels")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        count, 0,
        "account deletion cascades through both ownership paths"
    );
}
