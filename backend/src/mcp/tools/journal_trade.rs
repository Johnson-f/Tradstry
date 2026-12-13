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

use super::{
    common::{revision, trade_brief},
    get_playbooks::{Selection, review_json},
};
use crate::trades::{
    behavior::MarketRegime,
    labels::{self, LabelInput, LabelKind, LabelRef},
    notes::{self, NoteDocument},
    playbooks::{self, PlaybookAction, PlaybookChange, PlaybookReview, RuleAnswer, RuleState},
    read::{self, TradeRow},
    rebuild,
    service::{self, AnnotationInput},
};
use async_graphql::ID;
use rust_decimal::{Decimal, prelude::FromPrimitive};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum State {
    Followed,
    Broken,
    NotApplicable,
    Clear,
}
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Answer {
    rule_id: String,
    state: State,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Assignment {
    /// Use the active default label IDs and version from get_playbooks detail.
    Apply {
        playbook_id: String,
        version: i32,
        selections: Option<Vec<Selection>>,
        edge_ids: Vec<String>,
        entry_tactic_ids: Vec<String>,
    },
    Detach {
        playbook_id: String,
    },
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    trade_id: String,
    revision: String,
    note: Option<String>,
    market: Option<MarketRegime>,
    initial_stop: Option<f64>,
    planned_risk: Option<f64>,
    /// Existing active names or IDs, resolved within kind. Use IDs for ambiguous names.
    tags: Option<Vec<String>>,
    mistakes: Option<Vec<String>>,
    /// Only when the trader explicitly requests creation.
    create_tags: Option<Vec<String>>,
    create_mistakes: Option<Vec<String>>,
    playbook: Option<Assignment>,
    answers: Option<Vec<Answer>>,
    /// True only when explicitly asked to save an incomplete checklist.
    #[serde(default)]
    save_partial: bool,
}

pub(super) async fn current(
    tx: &mut Tx<'_>,
    user: Uuid,
    key: &str,
    expected: &str,
) -> operations::Result<TradeRow> {
    rebuild::lock(tx, user).await?;
    labels::lock(tx, user).await?;
    let row = sqlx::query_as::<_, TradeRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} WHERE t.user_id=$1 AND t.id=$2 AND t.parent_id IS NULL",
        read::TRADE_COLUMNS
    )))
    .bind(user)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(TradeError::NotFound)?;
    if revision(&row) != expected || row.anchor_key.is_none() {
        return Err(TradeError::Conflict);
    }
    Ok(row)
}

pub(super) fn draft(row: &TradeRow) -> AnnotationInput {
    let ids = |labels: &[LabelRef]| {
        labels
            .iter()
            .map(|l| l.id.0.parse::<Uuid>().expect("database label UUID"))
            .collect()
    };
    AnnotationInput {
        playbook_change: None,
        notes: row
            .notes
            .as_ref()
            .map_or_else(NoteDocument::default, |n| NoteDocument(n.0.clone())),
        edge_ids: ids(&row.edges.0),
        entry_tactic_ids: ids(&row.entry_tactics.0),
        tag_ids: ids(&row.tags.0),
        mistake_ids: ids(&row.mistakes.0),
        initial_stop: row.initial_stop,
        planned_risk: row.planned_risk,
        behavior: row.behavior,
    }
}

pub(super) async fn persist(
    tx: &mut Tx<'_>,
    user: Uuid,
    row: &TradeRow,
    input: &AnnotationInput,
    initial: Option<Vec<RuleAnswer>>,
) -> operations::Result<(TradeRow, Option<PlaybookReview>)> {
    let (_, review, removed) = service::save_entry_in(
        tx,
        user,
        row.workspace_id,
        &row.id,
        row.annotation_version,
        input,
        initial,
    )
    .await?;
    if !removed.is_empty() {
        return Err(TradeError::Conflict);
    }
    let saved = read::trade(&mut **tx, user, row.workspace_id, &row.id)
        .await?
        .ok_or(TradeError::Conflict)?;
    Ok((saved, review))
}

async fn add_labels(
    tx: &mut Tx<'_>,
    user: Uuid,
    kind: LabelKind,
    names: &[String],
    create: bool,
    selected: &mut Vec<Uuid>,
) -> operations::Result<()> {
    if names.is_empty() || names.len() > 30 {
        return invalid("Supply 1–30 names, or omit this field.");
    }
    for name in names {
        let normalized = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let matches = sqlx::query_as::<_, (Uuid, bool)>(
            "SELECT id,archived_at IS NULL FROM journal_labels
             WHERE user_id=$1 AND kind=$2 AND
             (CASE WHEN $4::uuid IS NULL THEN lower(btrim(name))=lower($3) ELSE id=$4 END)",
        )
        .bind(user)
        .bind(kind.as_str())
        .bind(&normalized)
        .bind(if create {
            None
        } else {
            normalized.parse::<Uuid>().ok()
        })
        .fetch_all(&mut **tx)
        .await?;
        let key = match matches.as_slice() {
            [(key, true)] => *key,
            [] if create => {
                labels::create_in(
                    tx,
                    user,
                    kind,
                    &LabelInput {
                        name: name.clone(),
                        ..Default::default()
                    },
                )
                .await?
                .id
            }
            _ => {
                return Err(TradeError::Invalid(
                    "missing_label",
                    format!(
                        "Check {} “{name}” with get_playbooks. Choose an active label or explicitly create a new name.",
                        kind.as_str()
                    ),
                ));
            }
        };
        if !selected.contains(&key) {
            selected.push(key);
        }
    }
    Ok(())
}

fn price(v: Option<f64>, old: Option<Decimal>) -> operations::Result<Option<Decimal>> {
    match v {
        None => Ok(old),
        Some(n) => match Decimal::from_f64(n) {
            Some(d) => Ok(Some(d.round_dp(6))),
            None => invalid("Invalid amount."),
        },
    }
}
fn review_fields(row: &TradeRow, review: Option<&PlaybookReview>) -> Value {
    json!({"initialStop":row.initial_stop,"plannedRisk":row.planned_risk,"market":row.behavior.market_regime,
        "review":review.map(|r|review_json(r,0)),"tags":row.tags.iter().map(|l|&l.name).collect::<Vec<_>>(),"mistakes":row.mistakes.iter().map(|l|&l.name).collect::<Vec<_>>(),"edges":row.edges.0,"entryTactics":row.entry_tactics.0})
}

async fn apply(tx: &mut Tx<'_>, user: Uuid, p: Patch) -> operations::Result<Change> {
    let row = current(tx, user, &p.trade_id, &p.revision).await?;
    let mut input = draft(&row);
    let mut changed = Vec::new();
    if p.note.is_none()
        && p.market.is_none()
        && p.initial_stop.is_none()
        && p.planned_risk.is_none()
        && p.tags.is_none()
        && p.mistakes.is_none()
        && p.create_mistakes.is_none()
        && p.create_tags.is_none()
        && p.playbook.is_none()
        && p.answers.is_none()
    {
        return Err(TradeError::Invalid(
            "missing_change",
            "What would you like to record for this trade?".into(),
        ));
    }
    if let Some(text) = &p.note {
        if text.trim().is_empty() {
            return invalid("Give note text to append.");
        }
        input.notes = NoteDocument(notes::append_text(&input.notes.0, text.trim()));
        changed.push("note");
    }
    for (kind, existing, new, selected, key) in [
        (
            LabelKind::Tag,
            p.tags,
            p.create_tags,
            &mut input.tag_ids,
            "tags",
        ),
        (
            LabelKind::Mistake,
            p.mistakes,
            p.create_mistakes,
            &mut input.mistake_ids,
            "mistakes",
        ),
    ] {
        let count = selected.len();
        if let Some(names) = existing {
            add_labels(tx, user, kind, &names, false, selected).await?;
        }
        if let Some(names) = new {
            add_labels(tx, user, kind, &names, true, selected).await?;
        }
        if selected.len() != count {
            changed.push(key)
        }
    }
    input.initial_stop = price(p.initial_stop, row.initial_stop)?;
    input.planned_risk = price(p.planned_risk, row.planned_risk)?;
    input.behavior.market_regime = p.market.or(row.behavior.market_regime);
    let mut replace = false;
    for (field, different, recorded) in [
        (
            "initialStop",
            input.initial_stop != row.initial_stop,
            row.initial_stop.is_some(),
        ),
        (
            "plannedRisk",
            input.planned_risk != row.planned_risk,
            row.planned_risk.is_some(),
        ),
        (
            "market",
            input.behavior.market_regime != row.behavior.market_regime,
            row.behavior.market_regime.is_some(),
        ),
    ] {
        if different {
            changed.push(field);
            replace |= recorded;
        }
    }
    let old = match (row.annotation_id, row.annotation_version, &row.playbook) {
        (Some(key), Some(v), Some(_)) => Some(playbooks::review(tx, user, key, v).await?),
        _ => None,
    };
    let mut applying = false;
    if let Some(assignment) = p.playbook {
        match assignment {
            Assignment::Detach { playbook_id } => {
                if p.answers.is_some() {
                    return invalid("Cannot detach and answer together.");
                }
                input.playbook_change = Some(PlaybookChange {
                    selections: None,
                    action: PlaybookAction::Clear,
                    id: ID(playbook_id),
                    version: None,
                    answers: None,
                    edge_ids: None,
                    entry_tactic_ids: None,
                });
                replace = true;
            }
            Assignment::Apply {
                playbook_id,
                version,
                selections,
                edge_ids,
                entry_tactic_ids,
            } => {
                let book_id = id(&playbook_id)?;
                let explicit = selections.is_some();
                let wanted = selections
                    .unwrap_or_default()
                    .into_iter()
                    .map(Selection::domain)
                    .collect::<Vec<_>>();
                let wanted_key = playbooks::selection_key(&wanted)?;
                let target = if let Some(r) = &old
                    && r.snapshot.id.0 == book_id.to_string()
                    && explicit
                    && playbooks::selection_key(&r.snapshot.selections)? == wanted_key
                {
                    r.snapshot.clone()
                } else {
                    playbooks::effective(playbooks::get(tx, user, book_id).await?, &wanted)?
                };
                let target_key = playbooks::selection_key(&target.selections)?;
                if old.as_ref().is_some_and(|r| {
                    r.snapshot.id.0 == book_id.to_string()
                        && playbooks::selection_key(&r.snapshot.selections)
                            .is_ok_and(|key| key == target_key)
                }) {
                    if old.as_ref().unwrap().snapshot.version != version {
                        return Err(TradeError::Conflict);
                    }
                } else {
                    applying = true;
                    replace |= old.is_some();
                    input.playbook_change = Some(PlaybookChange {
                        selections: Some(target.selections.clone()),
                        action: PlaybookAction::Apply,
                        id: ID(book_id.to_string()),
                        version: Some(version),
                        edge_ids: Some(edge_ids.into_iter().map(ID).collect()),
                        entry_tactic_ids: Some(entry_tactic_ids.into_iter().map(ID).collect()),
                        answers: None,
                    });
                }
            }
        }
        if input.playbook_change.is_some() {
            changed.push("playbook");
        }
    }
    let mut initial = None;
    let answering = p
        .answers
        .as_ref()
        .is_some_and(|items| items.iter().any(|a| !matches!(a.state, State::Clear)));
    if let Some(answers) = p.answers {
        if answers.is_empty() || answers.len() > 100 {
            return invalid("Give one answer per specified rule. Use clear to remove an answer.");
        }
        let mut merged = BTreeMap::new();
        if !applying {
            let r = old.as_ref().ok_or_else(|| {
                TradeError::Invalid("missing_playbook", "Which playbook did you use?".into())
            })?;
            for a in &r.answers {
                merged.insert(a.rule_id.0.clone(), a.state);
            }
        }
        let mut seen = HashSet::new();
        let mut modified = false;
        for a in answers {
            if !seen.insert(a.rule_id.clone()) {
                return invalid("Answer each rule once.");
            }
            let before = merged.get(&a.rule_id).copied();
            let state = match a.state {
                State::Followed => Some(RuleState::Followed),
                State::Broken => Some(RuleState::Broken),
                State::NotApplicable => Some(RuleState::NotApplicable),
                State::Clear => None,
            };
            if before != state {
                modified = true;
                replace |= before.is_some();
            }
            if let Some(s) = state {
                merged.insert(a.rule_id, s);
            } else if merged.remove(&a.rule_id).is_none() {
                return invalid("Only recorded answers can be cleared.");
            }
        }
        if modified {
            changed.push("answers");
            let answers = merged
                .into_iter()
                .map(|(key, state)| RuleAnswer {
                    rule_id: ID(key),
                    state,
                })
                .collect();
            if applying {
                initial = Some(answers)
            } else {
                let b = &old.as_ref().unwrap().snapshot;
                input.playbook_change = Some(PlaybookChange {
                    selections: Some(b.selections.clone()),
                    action: PlaybookAction::Answer,
                    id: b.id.clone(),
                    version: Some(b.version),
                    answers: Some(answers),
                    edge_ids: None,
                    entry_tactic_ids: None,
                });
            }
        }
    }
    if changed.is_empty() {
        return Ok(Change::unchanged(
            json!({"tradeId":row.id,"revision":p.revision}),
        ));
    }
    let (saved, review) = persist(tx, user, &row, &input, initial).await?;
    if answering
        && !p.save_partial
        && let Some(r) = &review
        && r.overall.pending > 0
    {
        let pending = review_json(r, 0);
        return Err(TradeError::Invalid(
            "missing_answers",
            format!(
                "Ask about the remaining rules or get permission to save just this subset. Remaining rules {}",
                pending["pending"]
            ),
        ));
    }
    let mut result = Change::saved(
        json!({"tradeId":row.id,"annotationId":saved.annotation_id,"version":saved.annotation_version,"revision":revision(&saved)}),
        json!({"trade":trade_brief(&saved),"changed":changed,"review":review.as_ref().map(|r|review_json(r,0))}),
    );
    if replace {
        result.preview = Some(
            json!({"tradeId":row.id,"revision":p.revision,"changed":changed,"appendNote":p.note,"before":review_fields(&row,old.as_ref()),"after":review_fields(&saved,review.as_ref()),"discardsChecklist":changed.contains(&"playbook")}),
        );
    }
    Ok(result)
}

#[tool_router(router = journal_trade_router, vis = "pub(super)")]
impl TradstryMcp {
    /// Ask which edges and entry tactics the trader used; multiple tactics can apply to one trade. Read get_playbooks with those selections and use its effective checklist and active label IDs. Reapplying the same selections preserves saved rules. Changing selections confirms before clearing all old answers, including shared answers.
    /// Patch a specific journal entry using its current revision. Only save trader-provided facts. Ask about missing rules or ambiguous choices. Apply one strategy and answer its rules together. Add tags or mistakes only.
    /// Use operation_id from a fresh read. Retry unchanged with the same ID. For confirmation_required, show the preview and wait for approval before supplying confirmation_token.
    #[tool(name = "journal_trade", meta = writes(),annotations(title = "journal trade",read_only_hint=false,destructive_hint=true,idempotent_hint=true,open_world_hint=false))]
    async fn journal_trade(
        &self,
        Parameters(args): Parameters<operations::Request<Patch>>,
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
            "journal_trade",
            &args.operation_id,
            args.confirmation_token.as_deref(),
            json!(&args.command),
            move |tx| Box::pin(apply(tx, user, args.command)),
        )
        .await)
    }
}
