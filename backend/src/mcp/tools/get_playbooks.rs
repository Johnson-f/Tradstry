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
        /// Read this edge card's own rules, including archived cards.
        edge_id: Option<String>,
        /// Read this tactic card's own rules within edge_id.
        tactic_id: Option<String>,
        /// The edges and tactics actually used. Read their combined effective checklist before applying.
        selections: Option<Vec<Selection>>,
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

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    /// Edge card ID from get_playbooks, not the label ID.
    pub edge_id: String,
    /// All tactic card IDs used within this edge. Several may be selected.
    pub tactic_ids: Vec<String>,
}
impl Selection {
    pub fn domain(self) -> playbooks::Selection {
        playbooks::Selection {
            edge_id: async_graphql::ID(self.edge_id),
            tactic_ids: self.tactic_ids.into_iter().map(async_graphql::ID).collect(),
        }
    }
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

pub(super) fn tactic_json(t: &playbooks::Tactic) -> Value {
    json!({"id":t.id,"label":t.label,"position":t.position,"archived":t.archived,"entryRules":t.entry_rules,"exitRules":t.exit_rules})
}
pub(super) fn edge_json(e: &playbooks::Edge) -> Value {
    json!({"id":e.id,"label":e.label,"position":e.position,"archived":e.archived,"entryRules":e.entry_rules,"exitRules":e.exit_rules,
        "tactics":e.tactics.iter().map(|t|json!({"id":t.id,"label":t.label,"position":t.position,"archived":t.archived,"entryRuleCount":t.entry_rules.len(),"exitRuleCount":t.exit_rules.len()})).collect::<Vec<_>>()})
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
        "formatVersion":b.format_version,"selectedEdges":b.selected_edges,
        "selections":b.selections.iter().map(|s|json!({"edgeId":s.edge_id,"tacticIds":s.tactic_ids})).collect::<Vec<_>>(),
        "ruleGroups":b.rule_groups.iter().map(|g|json!({"name":g.name,"edgeId":g.edge_id,"tacticId":g.tactic_id,"entryRuleIds":g.entry_rule_ids,"exitRuleIds":g.exit_rule_ids})).collect::<Vec<_>>(),
        "sharedEntryRuleIds":b.shared_entry_rule_ids,"sharedExitRuleIds":b.shared_exit_rule_ids,
        "structure":b.structure.iter().map(|e|json!({"id":e.id,"label":e.label,"position":e.position,"archived":e.archived,
            "entryRuleCount":e.entry_rules.len(),"exitRuleCount":e.exit_rules.len(),"tactics":edge_json(e)["tactics"]})).collect::<Vec<_>>(),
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
    /// Read playbooks, edges, tactics and labels across workspaces. Detail lists edge/tactic cards; edge_id returns selectedEdge's own rules and edge_id+tactic_id returns selectedTactic's own rules, including archived cards. Pass selections to read the combined effective checklist: playbook rules once, each selected edge once, and every selected tactic. Only choose tactics the trader used. Never copy effective rules into a card edit. For an assigned trade use its saved checklist from get_trades.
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
                edge_id,
                tactic_id,
                selections,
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
                if let Some(key) = &edge_id {
                    let Some(edge) = book.structure.iter().find(|e| e.id.0 == *key) else {
                        return Ok(tool_error("Choose an edge card ID from this playbook."));
                    };
                    data["selectedEdge"] = edge_json(edge);
                    if let Some(key) = &tactic_id {
                        let Some(tactic) = edge.tactics.iter().find(|t| t.id.0 == *key) else {
                            return Ok(tool_error("Choose a tactic card ID within this edge."));
                        };
                        data["selectedTactic"] = tactic_json(tactic);
                    }
                } else if tactic_id.is_some() {
                    return Ok(tool_error("Provide edge_id when reading a tactic."));
                }
                data["assignable"] = json!(false);
                data["effective"] = Value::Null;
                if selections.is_some() || book.structure.is_empty() {
                    let explicit = selections.is_some();
                    let wanted = selections
                        .unwrap_or_default()
                        .into_iter()
                        .map(Selection::domain)
                        .collect::<Vec<_>>();
                    match playbooks::effective(book.clone(), &wanted) {
                        Ok(effective) => {
                            data["assignable"] = json!(!book.archived);
                            data["effective"] = book_json(&effective, offset.unwrap_or_default());
                        }
                        Err(e) if explicit => return Ok(operations::failure(e)),
                        Err(_) => {
                            data["nextActions"] = json!([
                                "Add rules or edge/tactic cards before assigning this playbook."
                            ]);
                        }
                    }
                } else {
                    data["nextActions"] = json!([
                        "Ask which edges and tactics were used, then read detail with selections for the complete checklist. Archived cards can be read but must be restored before new assignments."
                    ]);
                }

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
