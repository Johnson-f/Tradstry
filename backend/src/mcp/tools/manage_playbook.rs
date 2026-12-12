use super::{
    TradstryMcp,
    common::{caller, writes},
};
use crate::{
    mcp::operations::{self, Change, Tx, id, invalid},
    trades::service::TradeError,
};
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

use super::get_playbooks::{book_json, label_json};
use crate::trades::{
    labels::{self, LabelInput, LabelKind},
    notes::{self, NoteDocument},
    playbooks::{self, Playbook, PlaybookInput, PlaybookRule, Write},
};
use async_graphql::ID;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Keep the original ID for an existing rule. Omit it for a new rule.
    id: Option<String>,
    #[schemars(length(min = 1, max = 500))]
    text: String,
}
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    name: Option<String>,
    /// Supply the full ordered section when changing rules.
    entry_rules: Option<Vec<Rule>>,
    exit_rules: Option<Vec<Rule>>,
    edge_ids: Option<Vec<String>>,
    entry_tactic_ids: Option<Vec<String>>,
    append_guidance: Option<String>,
    replace_guidance: Option<String>,
}
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    name: Option<String>,
    description: Option<String>,
    color: Option<String>,
    position: Option<i32>,
}
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum BookAction {
    Create {
        fields: Definition,
    },
    Edit {
        id: String,
        version: i32,
        fields: Definition,
    },
    Archive {
        id: String,
        version: i32,
    },
    Restore {
        id: String,
        version: i32,
    },
}
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum LabelAction {
    Create {
        kind: LabelKind,
        fields: Metadata,
    },
    Edit {
        id: String,
        revision: String,
        fields: Metadata,
    },
    Archive {
        id: String,
        revision: String,
    },
    Restore {
        id: String,
        revision: String,
    },
}
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum Manage {
    Playbook(BookAction),
    Label(LabelAction),
}

fn definition(fields: Definition, old: Option<&Playbook>) -> operations::Result<PlaybookInput> {
    let rules = |patch: Option<Vec<Rule>>,
                 current: Option<&Vec<PlaybookRule>>|
     -> operations::Result<Vec<PlaybookRule>> {
        let Some(patch) = patch else {
            return Ok(current.cloned().unwrap_or_default());
        };
        patch
            .into_iter()
            .map(|r| {
                let key = match r.id {
                    Some(key)
                        if old.is_some_and(|b| {
                            b.entry_rules
                                .iter()
                                .chain(&b.exit_rules)
                                .any(|r| r.id.0 == key)
                        }) =>
                    {
                        key
                    }
                    Some(_) => {
                        return invalid(
                            "Use a rule ID from this definition, or omit it for a new rule.",
                        );
                    }
                    None => crate::db::new_id().to_string(),
                };
                Ok(PlaybookRule {
                    id: ID(key),
                    text: r.text,
                })
            })
            .collect()
    };
    let ids = |patch: Option<Vec<String>>, current: Option<&Vec<labels::LabelRef>>| match patch {
        Some(v) => v.into_iter().map(ID).collect(),
        None => current
            .into_iter()
            .flatten()
            .map(|l| l.id.clone())
            .collect(),
    };
    let notes = old.map_or_else(|| NoteDocument::default().0, |b| b.notes.clone());
    let notes = match (fields.append_guidance, fields.replace_guidance) {
        (Some(_), Some(_)) => return invalid("Choose append or replace for guidance."),
        (Some(s), None) => notes::append_text(&notes, &s),
        (None, Some(s)) => NoteDocument::from(s).0,
        _ => notes,
    };
    Ok(PlaybookInput {
        name: fields
            .name
            .or_else(|| old.map(|b| b.name.clone()))
            .unwrap_or_default(),
        entry_rules: rules(fields.entry_rules, old.map(|b| &b.entry_rules))?,
        exit_rules: rules(fields.exit_rules, old.map(|b| &b.exit_rules))?,
        edge_ids: ids(fields.edge_ids, old.map(|b| &b.edges)),
        entry_tactic_ids: ids(fields.entry_tactic_ids, old.map(|b| &b.entry_tactics)),
        notes: Some(notes),
    })
}

impl Metadata {
    fn patch(self, old: Option<&labels::Label>) -> LabelInput {
        LabelInput {
            name: self
                .name
                .or_else(|| old.map(|l| l.name.clone()))
                .unwrap_or_default(),
            description: self
                .description
                .or_else(|| old.map(|l| l.description.clone()))
                .unwrap_or_default(),
            color: self.color.or_else(|| old.and_then(|l| l.color.clone())),
            position: self.position.or_else(|| old.map(|l| l.position)),
        }
    }
}

async fn apply(tx: &mut Tx<'_>, user: Uuid, command: Manage) -> operations::Result<Change> {
    labels::lock(tx, user).await?;
    match command {
        Manage::Playbook(action) => {
            let (book_id, before, write, replace) = match action {
                BookAction::Create { fields } => (
                    crate::db::new_id(),
                    None,
                    Write::Create(definition(fields, None)?),
                    false,
                ),
                BookAction::Edit {
                    id: key,
                    version,
                    fields,
                } => {
                    let key = id(&key)?;
                    let old = playbooks::get(tx, user, key).await?;
                    let replace = fields.replace_guidance.is_some();
                    let input = definition(fields, Some(&old))?;
                    (key, Some(old), Write::Edit(version, input), replace)
                }
                BookAction::Archive {
                    id: ref key,
                    version,
                }
                | BookAction::Restore {
                    id: ref key,
                    version,
                } => {
                    let key = id(key)?;
                    let old = playbooks::get(tx, user, key).await?;
                    let archive = matches!(action, BookAction::Archive { .. });
                    if old.version != version {
                        return Err(TradeError::Conflict);
                    }
                    if old.archived == archive {
                        return Ok(Change::unchanged(
                            json!({"playbookId":key,"version":version}),
                        ));
                    }
                    (key, Some(old), Write::Archive(version, archive), false)
                }
            };
            let saved = playbooks::write_in(tx, user, book_id, write).await?;
            let mut result = Change::saved(
                json!({"playbookId":book_id,"version":saved.version}),
                book_json(&saved, 0),
            );
            if let Some(old) = before {
                let usage:i64=sqlx::query_scalar("SELECT count(*) FROM trade_annotations WHERE user_id=$1 AND playbook_id=$2 AND orphaned_at IS NULL")
                    .bind(user).bind(book_id).fetch_one(&mut **tx).await?;
                let mut after = book_json(&saved, 0);
                // Fresh rule IDs are assigned only on commit. Bind the preview to text and order.
                for section in ["entryRules", "exitRules"] {
                    for rule in after[section].as_array_mut().unwrap() {
                        if !old
                            .entry_rules
                            .iter()
                            .chain(&old.exit_rules)
                            .any(|r| rule["id"] == r.id.0)
                        {
                            rule["id"] = Value::Null;
                        }
                    }
                }
                result.preview = Some(json!({
                    "before":book_json(&old,0),"after":after,"tradeCount":usage,
                    "impact":"Existing trade checklists stay unchanged.",
                    "warning":replace.then_some("Replacing guidance removes its formatting.")
                }));
            }
            Ok(result)
        }
        Manage::Label(action) => {
            let mut before = None;
            let saved = match action {
                LabelAction::Create { kind, fields } => {
                    labels::create_in(tx, user, kind, &fields.patch(None)).await?
                }
                other => {
                    let (key, revision) = match &other {
                        LabelAction::Edit {
                            id: key, revision, ..
                        }
                        | LabelAction::Archive { id: key, revision }
                        | LabelAction::Restore { id: key, revision } => (id(key)?, revision),
                        _ => unreachable!(),
                    };
                    let old = labels::load(tx, user, key).await?;
                    let value = label_json(&old);
                    if value["revision"] != *revision {
                        return Err(TradeError::Conflict);
                    }
                    before = Some(value);
                    if let LabelAction::Edit { fields, .. } = other {
                        labels::update_in(tx, user, key, &fields.patch(Some(&old))).await?
                    } else {
                        let archive = matches!(other, LabelAction::Archive { .. });
                        if old.archived_at.is_some() == archive {
                            return Ok(Change::unchanged(
                                json!({"labelId":key,"revision":revision}),
                            ));
                        }
                        labels::set_archived_in(tx, user, key, archive).await?
                    }
                }
            };
            let mut data = label_json(&saved);
            let mut result = Change::saved(
                json!({"labelId":saved.id,"revision":data["revision"]}),
                data.clone(),
            );
            if let Some(old) = before {
                data.as_object_mut().unwrap().remove("revision");
                result.preview = Some(json!({"before":old,"after":data}));
            }
            Ok(result)
        }
    }
}

#[tool_router(router = manage_playbook_router, vis = "pub(super)")]
impl TradstryMcp {
    /// Create, edit, archive or restore one reusable playbook or shared label across workspaces. Preserve existing rule IDs and omit unchanged fields. Merge and deletion are website-only.
    /// Use operation_id from a fresh read. Retry unchanged with the same ID. For confirmation_required, show the preview and wait for approval before supplying confirmation_token.
    #[tool(name = "manage_playbook", meta = writes(),annotations(title = "manage playbook",read_only_hint=false,destructive_hint=true,idempotent_hint=true,open_world_hint=false))]
    async fn manage_playbook(
        &self,
        Parameters(args): Parameters<operations::Request<Manage>>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller(&parts)?;
        if let Some(refused) = self.require_write(caller) {
            return Ok(refused);
        }
        let user = caller.user_id;
        Ok(operations::execute(
            &self.pool,
            caller,
            "manage_playbook",
            &args.operation_id,
            args.confirmation_token.as_deref(),
            json!(&args.command),
            move |tx| Box::pin(apply(tx, user, args.command)),
        )
        .await)
    }
}
