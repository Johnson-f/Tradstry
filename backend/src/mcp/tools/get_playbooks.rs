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
use uuid::Uuid;

use super::{
    TradstryMcp,
    common::{ask, caller, internal, page, reads, respond, tool_error},
};
use crate::{
    mcp::operations::{self, hash},
    trades::{
        labels::{self, Label, LabelKind},
        notes,
        playbooks::{self, Playbook, PlaybookReview, RuleState},
    },
};

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[schemars(extend("type" = "object"))]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Catalog {
    List {
        name: Option<String>,
        #[serde(default)]
        include_archived: bool,
        limit: Option<u32>,
        cursor: Option<String>,
    },
    Detail {
        playbook_id: String,
        #[serde(default)]
        performance: bool,
        offset: Option<usize>,
    },
    Labels {
        kind: Option<LabelKind>,
        name: Option<String>,
        #[serde(default)]
        include_archived: bool,
        limit: Option<u32>,
        cursor: Option<String>,
    },
}

pub(super) fn label_json(l: &Label) -> Value {
    let mut v = json!({
        "id": l.id,
        "name": l.name,
        "kind": l.kind,
        "color": l.color,
        "description": l.description,
        "position": l.position,
        "archived": l.archived_at.is_some(),
        "tradeCount": l.trade_count,
        "playbookCount": l.playbook_count,
    });
    v["revision"] = json!(hash(&json!([l.updated_at, v])));
    v
}

pub(super) fn text_page(text: &str, offset: usize) -> (String, Option<usize>) {
    let mut chars = text.chars().skip(offset);
    let part = chars.by_ref().take(4000).collect();
    (part, chars.next().map(|_| offset + 4000))
}

pub(super) fn book_json(b: &Playbook, offset: usize) -> Value {
    let (notes, next) = text_page(&notes::plain_text(&b.notes), offset);
    json!({
        "id": b.id,
        "name": b.name,
        "version": b.version,
        "archived": b.archived,
        "entryRules": b.entry_rules,
        "exitRules": b.exit_rules,
        "notes": notes,
        "nextOffset": next,
        "edges": b.edges,
        "entryTactics": b.entry_tactics,
    })
}

pub(super) fn review_json(r: &PlaybookReview, offset: usize) -> Value {
    let answers = r
        .answers
        .iter()
        .map(|a| {
            let state = match a.state {
                RuleState::Followed => "followed",
                RuleState::Broken => "broken",
                RuleState::NotApplicable => "not_applicable",
            };
            json!({ "ruleId": a.rule_id, "state": state })
        })
        .collect::<Vec<_>>();
    let pending = r
        .snapshot
        .entry_rules
        .iter()
        .chain(&r.snapshot.exit_rules)
        .filter(|rule| !r.answers.iter().any(|a| a.rule_id == rule.id))
        .collect::<Vec<_>>();
    json!({
        "snapshot": book_json(&r.snapshot, offset),
        "answers": answers,
        "entry": r.entry,
        "exit": r.exit,
        "overall": r.overall,
        "pending": pending,
    })
}

#[tool_router(router = get_playbooks_router, vis = "pub(super)")]
impl TradstryMcp {
    /// Read reusable strategies across workspaces. List by exact name, get detail by ID with ordered rules and guidance, or look up labels by kind. Ask about ambiguous matches. For an assigned trade use its saved checklist from get_trades.
    #[tool(
        name = "get_playbooks",
        meta = reads(),
        annotations(
            title = "Read playbooks and labels",
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_playbooks(
        &self,
        Parameters(args): Parameters<Catalog>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let user = caller(&parts)?.user_id;
        let (key, items, filters, limit, cursor) = match args {
            Catalog::Detail {
                playbook_id,
                performance,
                offset,
            } => {
                let Ok(id) = playbook_id.parse::<Uuid>() else {
                    return Ok(tool_error("Use a playbook ID."));
                };
                let book = match playbooks::get(
                    &mut *self.pool.acquire().await.map_err(internal)?,
                    user,
                    id,
                )
                .await
                {
                    Ok(b) => b,
                    Err(e) => return Ok(operations::failure(e)),
                };
                let mut data = book_json(&book, offset.unwrap_or_default());
                let usage:i64=sqlx::query_scalar("SELECT count(*) FROM trade_annotations WHERE user_id=$1 AND playbook_id=$2 AND orphaned_at IS NULL")
                    .bind(user).bind(id).fetch_one(&self.pool).await.map_err(internal)?;
                data["tradeCount"] = json!(usage);
                if performance {
                    let report =
                        crate::analytics::playbook_report(&self.pool, user, None, None, None)
                            .await
                            .map_err(internal)?;
                    data["performance"] = json!(report.groups.get(&id));
                }
                return Ok(respond(
                    format!("{} · version {}", book.name, book.version),
                    data,
                ));
            }
            Catalog::List {
                name,
                include_archived,
                limit,
                cursor,
            } => {
                let items = playbooks::list(&self.pool, user, include_archived)
                    .await
                    .map_err(internal)?
                    .into_iter()
                    .filter(|b| {
                        name.as_ref()
                            .is_none_or(|n| b.name.eq_ignore_ascii_case(n.trim()))
                    })
                    .map(|b| json!(b))
                    .collect::<Vec<_>>();
                (
                    "playbooks",
                    items,
                    json!(["books", name, include_archived]),
                    limit,
                    cursor,
                )
            }
            Catalog::Labels {
                kind,
                name,
                include_archived,
                limit,
                cursor,
            } => {
                let items = labels::list(&self.pool, user, kind, include_archived)
                    .await
                    .map_err(internal)?
                    .iter()
                    .filter(|l| {
                        name.as_ref()
                            .is_none_or(|n| l.name.eq_ignore_ascii_case(n.trim()))
                    })
                    .map(label_json)
                    .collect::<Vec<_>>();
                (
                    "labels",
                    items,
                    json!(["labels", name, include_archived, kind]),
                    limit,
                    cursor,
                )
            }
        };
        let (range, mut data) =
            match page(user, filters.clone(), cursor.as_deref(), limit, items.len()) {
                Ok(v) => v,
                Err(e) => return Ok(tool_error(e)),
            };
        if filters[1].is_string() && items.len() > 1 {
            return Ok(ask("id", "Choose an exact ID.", json!(&items[range])));
        }
        let mut selected = items[range].to_vec();
        for item in &mut selected {
            item["operationId"] = json!(crate::db::new_id());
        }
        data[key] = json!(selected);
        Ok(respond(format!("{} {key}.", items.len()), data))
    }
}
