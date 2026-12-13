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
        /// Read this variation's own rules, including archived variations.
        /// Only active choices have an effective checklist for new assignments.
        variation_id: Option<String>,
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

pub(super) fn variation_json(v: &playbooks::Variation) -> Value {
    json!({"id":v.id,"name":v.name,"position":v.position,"archived":v.archived,"edges":v.edges,"entryTactics":v.entry_tactics,"entryRules":v.entry_rules,"exitRules":v.exit_rules})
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
        "variation":b.variation,"formatVersion":b.format_version,
        "sharedEntryRuleIds":b.shared_entry_rule_ids,"sharedExitRuleIds":b.shared_exit_rule_ids,
        "variations":b.variations.iter().map(|v|json!({"id":v.id,"name":v.name,"position":v.position,"archived":v.archived,
            "edges":v.edges,"entryTactics":v.entry_tactics,"entryRuleCount":v.entry_rules.len(),"exitRuleCount":v.exit_rules.len()})).collect::<Vec<_>>(),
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
    /// Read reusable strategies across workspaces. List by exact name, get detail by ID with ordered rules and guidance, or look up labels by kind. Ask about ambiguous matches. For an assigned trade use its saved checklist from get_trades. With variations, request detail using variation_id: selectedVariation contains its own editable rules, while effective combines shared and selected rules. Archived variations remain readable but cannot be newly assigned; check assignable. Never copy effective rules into a variation edit.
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
                variation_id,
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
                let wanted = match variation_id.as_deref().map(operations::id).transpose() {
                    Ok(key) => key.map(|key| async_graphql::ID(key.to_string())),
                    Err(e) => return Ok(operations::failure(e)),
                };
                let selected = if let Some(key) = &wanted {
                    let Some(variation) = book.variations.iter().find(|v| v.id == *key) else {
                        return Ok(tool_error("Choose a variation ID from this playbook."));
                    };
                    data["selectedVariation"] = variation_json(variation);
                    Some(variation)
                } else {
                    None
                };
                data["assignable"] = json!(false);
                data["effective"] = Value::Null;
                if selected.is_some_and(|v| v.archived) {
                    data["nextActions"] = json!([
                        "This variation is archived. Its own rules are in selectedVariation and shared rules are at the top level. Restore it before assigning it to a new trade."
                    ]);
                } else if wanted.is_some()
                    || book.variations.iter().filter(|v| !v.archived).count() <= 1
                {
                    match playbooks::effective(book.clone(), wanted.as_ref()) {
                        Ok(effective) => {
                            data["assignable"] = json!(!book.archived);
                            data["effective"] = book_json(&effective, offset.unwrap_or_default());
                            if let Some(v) = &effective.variation {
                                data["selectedVariation"] = json!(
                                    book.variations
                                        .iter()
                                        .find(|b| b.id == v.id)
                                        .map(variation_json)
                                );
                            }
                        }
                        Err(e) if wanted.is_some() => return Ok(operations::failure(e)),
                        Err(_) => {
                            data["nextActions"] = json!([
                                "No active variation is available. Read an archived variation using variation_id, or restore one before assigning this playbook."
                            ]);
                        }
                    }
                } else {
                    data["nextActions"] = json!([
                        "Ask which variation, then read detail with variation_id for its complete effective checklist."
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
