//! What every tool needs: the caller, the workspace they named, how results
//! and errors read to an assistant, and the sign-in hints ChatGPT reads.

use axum::http::request::Parts;
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::America::New_York;
use rmcp::{
    ErrorData,
    model::{CallToolResult, ContentBlock, MetaObject},
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use super::TradstryMcp;
use crate::{
    mcp::auth::{McpCaller, READ_SCOPE, WRITE_SCOPE},
    trades::{notes, read::TradeRow},
};

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Workspace {
    pub id: Uuid,
    pub name: String,
}

fn security(scopes: &[&str]) -> MetaObject {
    let meta = json!({ "securitySchemes": [{ "type": "oauth2", "scopes": scopes }] });
    MetaObject(meta.as_object().cloned().unwrap_or_default())
}

/// ChatGPT reads which OAuth scopes a tool needs from its `_meta`.
pub(super) fn reads() -> MetaObject {
    security(&[READ_SCOPE])
}

pub(super) fn writes() -> MetaObject {
    security(&[READ_SCOPE, WRITE_SCOPE])
}

pub(super) fn caller(parts: &Parts) -> Result<&McpCaller, ErrorData> {
    parts
        .extensions
        .get::<McpCaller>()
        .ok_or_else(|| ErrorData::internal_error("the request was not authenticated", None))
}

pub(super) fn internal(_error: impl std::fmt::Display) -> ErrorData {
    tracing::error!("MCP read failed");
    ErrorData::internal_error("Tradstry could not answer that just now. Try again.", None)
}

pub(super) fn output_schema() -> std::sync::Arc<serde_json::Map<String, Value>> {
    std::sync::Arc::new(json!({
        "type":"object","additionalProperties":false,
        "required":["status","scope","data","missing","nextActions","warnings","asOf"],
        "properties":{
            "status":{"type":"string","enum":["ok","needs_input","confirmation_required","saved","unchanged","replayed","error","unknown"]},
            "scope":{"type":"object","properties":{"workspaceId":{"type":["string","null"]},"workspace":{"type":["string","null"]},"period":{"type":["string","null"]},"from":{"type":["string","null"]},"toExclusive":{"type":["string","null"]}}},
            "data":{"type":"object","description":"Mode-specific result. USD amounts are decimal strings. Ratios are fractions."},
            "missing":{"type":"array","items":{"type":"string"}},
            "nextActions":{"type":"array","items":{"type":"string"}},
            "warnings":{"type":"array","items":{"type":"string"}},
            "asOf":{"type":"string","format":"date-time"}
        }
    }).as_object().unwrap().clone())
}

pub(crate) fn reply(status: &str, summary: impl Into<String>, mut data: Value) -> CallToolResult {
    let summary = summary.into();
    let mut scope = json!({});
    for key in ["workspaceId", "workspace", "period", "from", "toExclusive"] {
        if let Some(v) = data.get(key) {
            scope[key] = v.clone();
        }
    }
    let object = data.as_object_mut().expect("MCP data is an object");
    let mut take = |key| object.remove(key).unwrap_or_else(|| json!([]));
    let missing = take("missing");
    let actions = take("nextActions");
    let warnings = take("warnings");
    let body = json!({"status":status,"data":data,"scope":scope,"missing":missing,"warnings":warnings,"nextActions":actions,"asOf":Utc::now()});
    let mut result = if matches!(status, "error" | "unknown") {
        CallToolResult::structured_error(body)
    } else {
        CallToolResult::structured(body)
    };
    result.content.insert(0, ContentBlock::text(summary));
    result
}

pub(super) fn tool_error(message: impl Into<String>) -> CallToolResult {
    let message = message.into();
    reply(
        "error",
        &message,
        json!({"code":"invalid_request","message":message}),
    )
}

pub(super) fn ask(field: &str, message: impl Into<String>, choices: Value) -> CallToolResult {
    let message = message.into();
    reply(
        "needs_input",
        &message,
        json!({"missing":[field],"choices":choices,"nextActions":[message]}),
    )
}

pub(super) fn respond(summary: impl Into<String>, mut data: Value) -> CallToolResult {
    data["operationId"] = json!(crate::db::new_id());
    reply("ok", summary, data)
}

pub(super) fn money(value: Decimal) -> String {
    let rounded = value.round_dp(2);
    let sign = if rounded.is_sign_negative() && !rounded.is_zero() {
        "−"
    } else {
        ""
    };
    format!("{sign}${:.2}", rounded.abs())
}

pub(super) fn signed_money(value: Decimal) -> String {
    if value > Decimal::ZERO {
        format!("+{}", money(value))
    } else {
        money(value)
    }
}

/// A 0–1 ratio as a whole percent.
pub(super) fn percent(ratio: Option<Decimal>) -> String {
    ratio.map_or("n/a".into(), |rate| {
        format!("{:.0}%", rate * Decimal::ONE_HUNDRED)
    })
}

pub(super) fn r_multiple(value: Option<Decimal>) -> String {
    value.map_or(String::new(), |r| format!("{:+.2}R", r))
}

pub(super) fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub(super) fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// New York midnight at the start of `YYYY-MM-DD`.
pub(super) fn day_start(day: &str) -> Result<DateTime<Utc>, String> {
    let date = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d")
        .map_err(|_| format!("\"{day}\" is not a date. Use YYYY-MM-DD."))?;
    New_York
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap_or_default())
        .earliest()
        .map(|start| start.with_timezone(&Utc))
        .ok_or_else(|| format!("\"{day}\" has no midnight in New York."))
}

pub(super) fn revision(row: &TradeRow) -> String {
    crate::mcp::operations::hash(&json!([
        row.workspace_id,
        row.id,
        row.anchor_key,
        row.children,
        row.annotation_id,
        row.annotation_version,
        row.parent_id,
        row.opened_at
    ]))
}

pub(super) fn page(
    user: Uuid,
    filters: Value,
    cursor: Option<&str>,
    limit: Option<u32>,
    total: usize,
) -> Result<(std::ops::Range<usize>, Value), String> {
    let count = limit.unwrap_or(20) as usize;
    if !(1..=50).contains(&count) {
        return Err("Use a limit from 1 to 50.".into());
    }
    let encode = |offset: usize| {
        format!(
            "{offset:x}.{}",
            crate::mcp::operations::hash(&json!([user, filters, offset]))
        )
    };
    let start = match cursor {
        None => 0,
        Some(c) => c
            .split_once('.')
            .and_then(|(s, _)| usize::from_str_radix(s, 16).ok())
            .filter(|&v| v <= total && encode(v) == c)
            .ok_or("Invalid cursor. Refresh the list.")?,
    };
    let end = (start + count).min(total);
    Ok((
        start..end,
        json!({"total":total,"truncated":end<total,"nextCursor":(end<total).then(||encode(end))}),
    ))
}

fn names(labels: &[crate::trades::labels::LabelRef]) -> Vec<&str> {
    labels.iter().map(|label| label.name.as_str()).collect()
}

/// A trade as an assistant needs it in a list: what, when, how it went, and
/// what the trader noted.
pub(super) fn trade_brief(row: &TradeRow) -> Value {
    let pending = row.rule_count.unwrap_or_default() - row.answered_count.unwrap_or_default();
    let status = match (row.answered_count, pending) {
        (None, _) => "unassigned",
        (_, 0) => "complete",
        (Some(0), _) => "unanswered",
        _ => "partial",
    };
    let has_note = row
        .notes
        .as_ref()
        .is_some_and(|n| !notes::plain_text(&n.0).is_empty());
    json!({
        "workspaceId":row.workspace_id,"revision":revision(row),"annotationId":row.annotation_id,"annotationVersion":row.annotation_version,
        "anchor":crate::mcp::operations::hash(&json!(row.anchor_key)), "hasNote":has_note,"hasPlaybook":row.playbook.is_some(),"playbook":row.playbook,
        "checklistStatus":status,"pendingRules":pending,
        "id": row.id,"operationId":crate::db::new_id(),
        "symbol": row.symbol,
        "underlying": row.underlying,
        "assetClass": row.asset_class,
        "direction": row.direction,
        "status": row.status,
        "openedAt": row.opened_at,
        "closedAt": row.closed_at,
        "quantity": row.max_quantity,
        "averageEntry": row.avg_entry,
        "averageExit": row.avg_exit,
        "net": row.net,
        "returnPercent": row.return_pct,
        "r": row.r_multiple(),
        "holdingSeconds": row.holding_seconds,
        "edges": names(&row.edges.0),
        "entryTactics": names(&row.entry_tactics.0),
        "tags": names(&row.tags.0),
        "mistakes": names(&row.mistakes.0),
        "journaled":has_note,
    })
}

/// "AAPL long, closed Jan 5: +$98.00 (+1.96R)".
pub(super) fn trade_line(row: &TradeRow) -> String {
    let when = row
        .closed_at
        .unwrap_or(row.opened_at)
        .with_timezone(&New_York)
        .format("%b %-d");
    let state = if row.status == "closed" {
        "closed"
    } else {
        "opened"
    };
    let net = row.net.map_or("open".into(), signed_money);
    let r = r_multiple(row.r_multiple());
    let r = if r.is_empty() { r } else { format!(" ({r})") };
    format!(
        "{} {}, {state} {when}: {net}{r}",
        row.symbol,
        row.direction.as_deref().unwrap_or("strategy")
    )
}

impl TradstryMcp {
    pub(super) async fn workspaces(&self, user_id: Uuid) -> Result<Vec<Workspace>, ErrorData> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, name FROM workspaces WHERE user_id = $1 ORDER BY created_at",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(internal)?;
        Ok(rows
            .into_iter()
            .map(|(id, name)| Workspace { id, name })
            .collect())
    }

    pub(super) fn find(all: &[Workspace], wanted: &str) -> Result<Workspace, String> {
        if let Some(w) = all.iter().find(|w| w.id.to_string() == wanted) {
            return Ok(w.clone());
        }
        let mut found = all.iter().filter(|w| w.name.eq_ignore_ascii_case(wanted));
        let names = all
            .iter()
            .map(|w| format!("{} ({})", w.name, w.id))
            .collect::<Vec<_>>()
            .join(", ");
        match (found.next(), found.next()) {
            (Some(w), None) => Ok(w.clone()),
            (None, _) => Err(format!(
                "No workspace called \"{wanted}\". Your workspaces: {names}."
            )),
            _ => Err(format!(
                "Several workspaces match. Choose an ID from {names}."
            )),
        }
    }

    /// The named workspace, or every workspace when none is named. An unknown
    /// name comes back as a message listing the user's workspaces.
    pub(super) async fn workspace(
        &self,
        user_id: Uuid,
        wanted: Option<&str>,
    ) -> Result<Result<Option<Workspace>, String>, ErrorData> {
        let Some(wanted) = wanted.map(str::trim).filter(|w| !w.is_empty() && *w != "*") else {
            return Ok(Ok(None));
        };
        let all = self.workspaces(user_id).await?;
        Ok(Self::find(&all, wanted).map(Some))
    }

    /// The named workspace, or every workspace in the list when none is named.
    pub(super) async fn workspace_list(
        &self,
        user_id: Uuid,
        wanted: Option<&str>,
    ) -> Result<Result<Vec<Workspace>, String>, ErrorData> {
        let all = self.workspaces(user_id).await?;
        Ok(
            match wanted.map(str::trim).filter(|w| !w.is_empty() && *w != "*") {
                Some(wanted) => Self::find(&all, wanted).map(|w| vec![w]),
                None => Ok(all),
            },
        )
    }

    /// Exactly one workspace: the named one, or the only one. With several and
    /// none named, the message asks the assistant to choose.
    pub(super) async fn one_workspace(
        &self,
        user_id: Uuid,
        wanted: Option<&str>,
    ) -> Result<Result<Workspace, String>, ErrorData> {
        let all = self.workspaces(user_id).await?;
        Ok(
            match wanted.map(str::trim).filter(|w| !w.is_empty() && *w != "*") {
                Some(wanted) => Self::find(&all, wanted),
                None if all.len() == 1 => Ok(all[0].clone()),
                None => Err(format!(
                    "Say which workspace to use: {}.",
                    all.iter()
                        .map(|w| format!("{} ({})", w.name, w.id))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            },
        )
    }

    /// Closed-trade statistics for a period, in one workspace or all of them.
    pub(super) async fn stats(
        &self,
        user_id: Uuid,
        workspace: Option<&Workspace>,
        window: crate::mcp::period::Window,
    ) -> Result<crate::analytics::Stats, ErrorData> {
        crate::analytics::stats(
            &self.pool,
            user_id,
            workspace.map(|w| w.id),
            window.from,
            window.to,
        )
        .await
        .map_err(internal)
    }

    /// Writes need the `tradstry:write` scope. The auth layer already answers
    /// `403` for these tools; this repeats it in the result for ChatGPT, which
    /// starts its account-linking screen from `_meta["mcp/www_authenticate"]`.
    pub(super) fn require_write(&self, caller: &McpCaller) -> Option<CallToolResult> {
        if caller.can_write {
            return None;
        }
        let mut result = tool_error(
            "This needs permission to edit the user's journal. Ask them to reconnect Tradstry and allow writing.",
        );
        let challenge = format!(
            r#"Bearer error="insufficient_scope", scope="{READ_SCOPE} {WRITE_SCOPE}", resource_metadata="{}", error_description="Editing your journal needs the tradstry:write permission""#,
            self.metadata_url
        );
        result.meta = Some(MetaObject(
            json!({ "mcp/www_authenticate": [challenge] })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        ));
        Some(result)
    }
}
