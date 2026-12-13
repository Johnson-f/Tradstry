use axum::http::request::Parts;
use rmcp::{
    ErrorData,
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    TradstryMcp,
    common::{
        ask, caller, day_start, internal, page, reads, respond, tool_error, trade_brief, trade_line,
    },
};
use crate::{
    mcp::operations,
    trades::{
        labels::{self, LabelKind},
        read::{self, TradeFilter},
    },
};
use chrono::NaiveDate;
use sqlx::{Postgres, QueryBuilder};
#[derive(Debug, Deserialize, Serialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    #[default]
    Opened,
    Closed,
    Executed,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Unassigned,
    Unanswered,
    Partial,
    Complete,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Open,
    Closed,
    #[default]
    Any,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Winners,
    Losers,
    #[default]
    Any,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    /// Biggest winners first.
    Best,
    /// Biggest losers first.
    Worst,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub label_kind: Option<LabelKind>,
    pub playbook_id: Option<String>,
    /// An edge card ID, including archived/deleted cards, or "none" for a
    /// playbook assignment without edge selections. Not a label ID.
    pub edge_id: Option<String>,
    /// A tactic card ID within edge_id. A trade may match several tactics.
    pub tactic_id: Option<String>,
    pub review_status: Option<ReviewStatus>,
    #[serde(default)]
    pub date_basis: Basis,
    #[serde(skip_serializing)]
    pub cursor: Option<String>,
    /// A ticker, or the start of one. Matches options by their underlying.
    pub symbol: Option<String>,
    /// Trades on or after this New York date, YYYY-MM-DD.
    pub from: Option<String>,
    /// Trades before the end of this New York date, YYYY-MM-DD.
    pub to: Option<String>,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub outcome: Outcome,
    /// An edge, entry tactic, tag or mistake name the trades carry.
    pub label: Option<String>,
    #[serde(default)]
    pub sort: Sort,
    /// How many trades to return, up to 50. Defaults to 20.
    pub limit: Option<u32>,
    /// A workspace name or ID. Leave it out to search every workspace.
    pub workspace: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(extend("type" = "object"))]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Query {
    Search(Search),
    Detail {
        trade_id: String,
        offset: Option<usize>,
        cursor: Option<String>,
        #[serde(default)]
        include_choices: bool,
    },
    Positions {
        workspace: Option<String>,
        limit: Option<u32>,
        cursor: Option<String>,
    },
    ReviewQueue {
        workspace: Option<String>,
        date: Option<String>,
        #[serde(default)]
        skip_ids: Vec<String>,
        limit: Option<u32>,
    },
}

#[tool_router(router=get_trades_router,vis="pub(super)")]
impl TradstryMcp {
    /// Search trades by symbol, label, dates, outcome, playbook, edge card or tactic card. Use edge_id="none" for assigned playbooks without edge selections; unassigned trades use review_status="unassigned". Provide edge_id with tactic_id. Use detail for the saved grouped checklist, fills, note and risk, positions for holdings, review_queue for a New York day. Ask which edges/tactics were used and about unanswered rules. After each save or skip refresh the queue with skip_ids.
    #[tool(name="get_trades",meta=reads(),annotations(title="Read trades and review queue",read_only_hint=true,destructive_hint=false,open_world_hint=false))]
    async fn get_trades(
        &self,
        Parameters(query): Parameters<Query>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller(&parts)?;
        let user = caller.user_id;
        let (args, queue, skip) = match query {
            Query::Search(s) => (s, false, vec![]),
            Query::Positions {
                workspace,
                limit,
                cursor,
            } => return self.open_positions(caller, workspace, limit, cursor).await,
            Query::Detail {
                trade_id,
                offset,
                cursor,
                include_choices,
            } => {
                return self
                    .get_trade(
                        caller,
                        trade_id,
                        offset.unwrap_or_default(),
                        cursor,
                        include_choices,
                    )
                    .await;
            }
            Query::ReviewQueue {
                workspace,
                date,
                skip_ids,
                limit,
            } => {
                let day = date.unwrap_or_else(|| {
                    chrono::Utc::now()
                        .with_timezone(&chrono_tz::America::New_York)
                        .date_naive()
                        .to_string()
                });
                (
                    Search {
                        workspace,
                        date_basis: Basis::Executed,
                        from: Some(day.clone()),
                        to: Some(day),
                        limit,
                        ..Default::default()
                    },
                    true,
                    skip_ids,
                )
            }
        };
        let selected = if queue {
            self.one_workspace(user, args.workspace.as_deref())
                .await?
                .map(Some)
        } else {
            self.workspace(user, args.workspace.as_deref()).await?
        };
        let w = match selected {
            Ok(w) => w.map(|v| v.id),
            Err(msg) => return Ok(ask("workspace", msg, json!(self.workspaces(user).await?))),
        };
        let from = match args.from.as_deref().map(day_start).transpose() {
            Ok(d) => d,
            Err(e) => return Ok(tool_error(e)),
        };
        let to = match args.to.as_deref() {
            None => None,
            Some(s) => match NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.succ_opt())
                .and_then(|d| day_start(&d.to_string()).ok())
            {
                Some(d) => Some(d),
                None => return Ok(tool_error("Use YYYY-MM-DD.")),
            },
        };
        if matches!((from,to),(Some(a),Some(b)) if a>=b) {
            return Ok(tool_error("From must be on or before to."));
        }
        let mut filter = TradeFilter {
            symbol: args.symbol.clone(),
            status: match args.status {
                Status::Open => Some("open".into()),
                Status::Closed => Some("closed".into()),
                Status::Any => None,
            },
            winners: match args.outcome {
                Outcome::Winners => Some(true),
                Outcome::Losers => Some(false),
                Outcome::Any => None,
            },
            playbook_id: match args.playbook_id.as_deref().map(operations::id).transpose() {
                Ok(v) => v,
                Err(e) => return Ok(operations::failure(e)),
            },
            ..Default::default()
        };
        match args.date_basis {
            Basis::Opened => {
                filter.from = from;
                filter.to = to;
            }
            Basis::Closed => {
                filter.closed_from = from;
                filter.closed_to = to;
            }
            Basis::Executed => {}
        }
        if let Some(name) = args.label.as_deref() {
            let all = labels::list(&self.pool, user, args.label_kind, true)
                .await
                .map_err(internal)?;
            let matches = all
                .iter()
                .filter(|l| l.name.eq_ignore_ascii_case(name.trim()) || l.id.to_string() == name)
                .collect::<Vec<_>>();
            let [label] = matches.as_slice() else {
                return Ok(ask(
                    "label",
                    "Choose a label by kind and ID.",
                    json!(
                        matches
                            .iter()
                            .map(|l| super::get_playbooks::label_json(l))
                            .collect::<Vec<_>>()
                    ),
                ));
            };
            match LabelKind::parse(&label.kind) {
                Some(LabelKind::Tag) => filter.tag_id = Some(label.id),
                Some(LabelKind::Mistake) => filter.mistake_id = Some(label.id),
                Some(LabelKind::EntryTactic) => filter.entry_tactic_id = Some(label.id),
                Some(LabelKind::Edge) => filter.edge_id = Some(label.id),
                None => return Ok(tool_error("Unknown label kind.")),
            }
        } else if args.label_kind.is_some() {
            return Ok(tool_error("Choose a label name or ID."));
        }
        let mut q = QueryBuilder::<Postgres>::new(
            "SELECT t.id FROM trades t LEFT JOIN trade_annotations a ON a.user_id=t.user_id AND a.trade_id=t.id AND a.orphaned_at IS NULL ",
        );
        if matches!(args.date_basis, Basis::Executed) {
            q.push(
                "JOIN LATERAL (
                SELECT max(f.executed_at) AS last_at FROM trade_fills f
                WHERE f.user_id=t.user_id AND (f.trade_id=t.id OR f.trade_id=ANY(t.children))
                  AND NOT f.derived AND f.fill_key NOT LIKE 'opening:%'
                  AND f.role IN ('open','add','flip_open','reduce','close','flip_close','orphan')",
            );
            if let Some(d) = from {
                q.push(" AND f.executed_at >= ").push_bind(d);
            }
            if let Some(d) = to {
                q.push(" AND f.executed_at < ").push_bind(d);
            }
            q.push(") activity ON activity.last_at IS NOT NULL");
        }
        read::push_filters(&mut q, user, w, &filter);
        if args.tactic_id.is_some() && args.edge_id.as_deref().is_none_or(|id| id == "none") {
            return Ok(tool_error("Provide an edge card ID with tactic_id."));
        }
        if let Some(edge) = args.edge_id.as_deref() {
            if edge == "none" {
                q.push(" AND a.playbook_id IS NOT NULL AND a.playbook_selection = '[]'::jsonb");
            } else {
                let key = match operations::id(edge) {
                    Ok(key) => key,
                    Err(e) => return Ok(operations::failure(e)),
                };
                let mut selection = json!({"edge_id":key});
                if let Some(tactic) = &args.tactic_id {
                    let key = match operations::id(tactic) {
                        Ok(key) => key,
                        Err(e) => return Ok(operations::failure(e)),
                    };
                    selection["tactic_ids"] = json!([key]);
                }
                q.push(" AND a.playbook_id IS NOT NULL AND a.playbook_selection @> ")
                    .push_bind(sqlx::types::Json(json!([selection])));
            }
        }
        if matches!(args.date_basis, Basis::Closed) {
            q.push(" AND t.closed_at IS NOT NULL");
        }
        if !skip.is_empty() {
            q.push(" AND t.id <> ALL(").push_bind(skip).push(")");
        }
        if queue || args.review_status.is_some() {
            q.push(
                " AND (CASE
                WHEN a.playbook_id IS NULL THEN 'unassigned'
                WHEN a.playbook_answers='{}' THEN 'unanswered'
                WHEN (SELECT count(*) FROM jsonb_object_keys(a.playbook_answers))
                    < jsonb_array_length(a.playbook_snapshot->'entry_rules')
                    + jsonb_array_length(a.playbook_snapshot->'exit_rules') THEN 'partial'
                ELSE 'complete' END) ",
            );
            if queue {
                q.push("<> 'complete'");
            } else {
                q.push("= ")
                    .push_bind(json!(args.review_status).as_str().unwrap().to_owned());
            }
        }
        q.push(" ORDER BY ");
        match args.sort {
            Sort::Best => {
                q.push("t.net DESC NULLS LAST");
            }
            Sort::Worst => {
                q.push("t.net ASC NULLS LAST");
            }
            _ => {
                q.push(match args.date_basis {
                    Basis::Opened => "t.opened_at",
                    Basis::Closed => "t.closed_at",
                    Basis::Executed => "activity.last_at",
                });
                if matches!(args.sort, Sort::Newest) {
                    q.push(" DESC");
                }
            }
        }
        q.push(",t.id");
        let ids: Vec<String> = q
            .build_query_scalar()
            .fetch_all(&self.pool)
            .await
            .map_err(internal)?;
        let (range, mut data) = match page(
            user,
            json!(["search", args, w]),
            args.cursor.as_deref(),
            args.limit,
            ids.len(),
        ) {
            Ok(v) => v,
            Err(e) => return Ok(tool_error(e)),
        };
        let keys = &ids[range];
        let mut rows = read::trades_by_id(&self.pool, user, keys)
            .await
            .map_err(internal)?;
        rows.sort_by_key(|row| keys.iter().position(|key| key == &row.id));
        let workspaces = self.workspaces(user).await?;
        let mut items = rows
            .iter()
            .map(|row| {
                let mut v = trade_brief(row);
                v["workspace"] = json!(
                    workspaces
                        .iter()
                        .find(|w| w.id == row.workspace_id)
                        .map(|w| &w.name)
                );
                v
            })
            .collect::<Vec<_>>();
        data["workspaceId"] = json!(w);
        data["dateBasis"] = json!(args.date_basis);
        data["edgeFilter"] = json!(args.edge_id);
        data["tacticFilter"] = json!(args.tactic_id);
        data["from"] = json!(from);
        data["toExclusive"] = json!(to);
        if queue {
            data["nextCursor"] = Value::Null;
            data["nextActions"] =
                json!(["Ask the trader. Refresh with skip_ids after saving or skipping."]);
            data["choices"] = self.choices(user).await?;
            if let Some(row) = rows.first() {
                items[0]["review"] = match self.checklist(user, row, 0).await {
                    Ok(v) => v,
                    Err(e) => return Ok(operations::failure(e)),
                };
            }
            data["warnings"] = json!([
                "Only recorded executions are included. Missing history can affect this queue."
            ]);
        }
        data["trades"] = json!(items);
        let summary = if rows.is_empty() {
            "No trades match.".into()
        } else {
            format!(
                "{} matching trades. {}",
                ids.len(),
                rows.iter()
                    .take(5)
                    .map(trade_line)
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        };
        Ok(respond(summary, data))
    }
}
