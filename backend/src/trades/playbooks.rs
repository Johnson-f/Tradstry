//! A user's reusable setups. The journal keeps the exact definition applied to each trade.
use super::{
    labels::{self, LabelKind, LabelRef},
    notes,
    service::{TradeError, invalid},
};
use async_graphql::{Enum, ID, InputObject, SimpleObject};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, PgPool, types::Json};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;
mod assignment;
mod variations;
pub(crate) use assignment::effective;
pub use assignment::{AssignmentPreview, preview};
pub use variations::{Variation, VariationInput, VariationRef};
type Result<T> = std::result::Result<T, TradeError>;

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject, InputObject)]
#[graphql(input_name = "PlaybookRuleInput")]
pub struct PlaybookRule {
    pub id: ID,
    pub text: String,
}

#[derive(Debug, Clone, SimpleObject, Serialize, Deserialize)]
pub struct Playbook {
    pub id: ID,
    pub name: String,
    pub version: i32,
    pub archived: bool,
    pub edges: Vec<LabelRef>,
    pub entry_tactics: Vec<LabelRef>,
    pub entry_rules: Vec<PlaybookRule>,
    pub exit_rules: Vec<PlaybookRule>,
    pub notes: Value,
    #[serde(default)]
    pub variations: Vec<Variation>,
    #[serde(default)]
    pub variation: Option<VariationRef>,
    #[serde(default)]
    pub format_version: i32,
    #[serde(default)]
    pub shared_entry_rule_ids: Vec<ID>,
    #[serde(default)]
    pub shared_exit_rule_ids: Vec<ID>,
}

#[derive(Debug, Clone, SimpleObject, Deserialize, Serialize)]
pub struct PlaybookRef {
    #[serde(default)]
    pub variation: Option<VariationRef>,
    pub id: ID,
    pub name: String,
    pub version: i32,
    pub archived: bool,
}

#[derive(InputObject)]
pub struct PlaybookInput {
    pub variations: Option<Vec<VariationInput>>,
    pub name: String,
    #[graphql(default)]
    pub edge_ids: Vec<ID>,
    #[graphql(default)]
    pub entry_tactic_ids: Vec<ID>,
    #[graphql(default)]
    pub entry_rules: Vec<PlaybookRule>,
    #[graphql(default)]
    pub exit_rules: Vec<PlaybookRule>,
    pub notes: Option<Value>,
}

fn uuid(id: &ID) -> Result<Uuid> {
    Uuid::parse_str(&id.0)
        .map_err(|_| TradeError::Invalid("INVALID_PLAYBOOK", "Invalid identifier".into()))
}

pub async fn list(pool: &PgPool, user: Uuid, archived: bool) -> Result<Vec<PlaybookRef>> {
    let rows = sqlx::query_as::<_, (Uuid, String, i32, bool)>(
        "SELECT id, name, record_version, archived_at IS NOT NULL
         FROM playbooks WHERE user_id = $1 AND ($2 OR archived_at IS NULL) ORDER BY lower(name), id",
    ).bind(user).bind(archived).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, version, archived)| PlaybookRef {
            variation: None,
            id: ID(id.to_string()),
            name,
            version,
            archived,
        })
        .collect())
}

pub async fn get(conn: &mut PgConnection, user: Uuid, id: Uuid) -> Result<Playbook> {
    let Json(mut book) = sqlx::query_scalar::<_, Json<Playbook>>(
        "SELECT jsonb_build_object(
            'id', p.id, 'name', p.name, 'version', p.record_version, 'archived', p.archived_at IS NOT NULL,
            'entry_rules', p.entry_rules, 'exit_rules', p.exit_rules, 'notes', p.notes,
            'edges', COALESCE(jsonb_agg(label ORDER BY position, lower(label_name), label_id)
                       FILTER (WHERE kind = 'edge'), '[]'),
            'entry_tactics', COALESCE(jsonb_agg(label ORDER BY position, lower(label_name), label_id)
                       FILTER (WHERE kind = 'entry_tactic'), '[]'))
         FROM playbooks p LEFT JOIN (
            SELECT x.playbook_id, x.label_id, l.position, l.name AS label_name, l.kind,
                jsonb_build_object('id', l.id, 'name', l.name, 'color', l.color,
                    'kind', l.kind, 'archived', l.archived_at IS NOT NULL) AS label
            FROM playbook_labels x JOIN journal_labels l ON l.id = x.label_id
         ) labels ON labels.playbook_id = p.id
         WHERE p.user_id = $1 AND p.id = $2 GROUP BY p.id",
    ).bind(user).bind(id).fetch_optional(&mut *conn).await?.ok_or(TradeError::NotFound)?;
    book.variations = variations::list(conn, user, id).await?;
    Ok(book)
}

fn trade_content(node: &Value) -> bool {
    node["type"] == "note-image"
        || node.pointer("/$/fillReference").is_some()
        || node["children"]
            .as_array()
            .is_some_and(|children| children.iter().any(trade_content))
}

fn validate(input: &mut PlaybookInput) -> Result<()> {
    input.name = input.name.trim().to_owned();
    if !(1..=100).contains(&input.name.chars().count()) {
        return invalid("INVALID_PLAYBOOK", "Enter a name up to 100 characters.");
    }
    if input.variations.as_ref().is_none_or(Vec::is_empty)
        && input.entry_rules.is_empty()
        && input.exit_rules.is_empty()
    {
        return invalid("INVALID_PLAYBOOK", "Add an entry or exit rule.");
    }
    if input.entry_rules.len() > 50 || input.exit_rules.len() > 50 {
        return invalid("INVALID_PLAYBOOK", "Use at most 50 rules in each section.");
    }
    let mut ids = HashSet::new();
    for rule in input.entry_rules.iter_mut().chain(&mut input.exit_rules) {
        rule.text = rule.text.trim().to_owned();
        let id = uuid(&rule.id)?;
        rule.id = ID(id.to_string());
        if !ids.insert(id) || !(1..=500).contains(&rule.text.chars().count()) {
            return invalid(
                "INVALID_PLAYBOOK",
                "Use unique rule IDs and 1–500 characters per rule.",
            );
        }
    }
    let doc = input
        .notes
        .get_or_insert_with(|| notes::NoteDocument::default().0);
    notes::validate(doc)?;
    if trade_content(&doc["root"]) {
        return invalid(
            "INVALID_PLAYBOOK",
            "Remove trade images and fill mentions from playbook notes.",
        );
    }
    Ok(())
}

pub enum Write {
    Create(PlaybookInput),
    Edit(i32, PlaybookInput),
    Archive(i32, bool),
}

fn write_error(e: sqlx::Error) -> TradeError {
    if let sqlx::Error::Database(db) = &e
        && db.is_unique_violation()
    {
        if db.constraint() == Some("active_playbook_name")
            || db.constraint() == Some("active_variation_name")
        {
            return TradeError::Invalid(
                "PLAYBOOK_EXISTS",
                "An active playbook or variation already has that name.".into(),
            );
        }
        return TradeError::Conflict;
    }
    e.into()
}

pub async fn write(pool: &PgPool, user: Uuid, id: Uuid, write: Write) -> Result<Playbook> {
    let mut tx = pool.begin().await?;
    let saved = write_in(&mut tx, user, id, write).await?;
    tx.commit().await?;
    Ok(saved)
}

pub(crate) async fn write_in(
    conn: &mut PgConnection,
    user: Uuid,
    id: Uuid,
    write: Write,
) -> Result<Playbook> {
    labels::lock(conn, user).await?;
    if let Write::Edit(expected, _) | Write::Archive(expected, _) = &write {
        let version = sqlx::query_scalar::<_, i32>(
            "SELECT record_version FROM playbooks WHERE id=$1 AND user_id=$2 FOR UPDATE",
        )
        .bind(id)
        .bind(user)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(TradeError::NotFound)?;
        if version != *expected {
            return Err(TradeError::Conflict);
        }
    }
    let create = matches!(write, Write::Create(_));
    match write {
        Write::Archive(_, archived) => {
            sqlx::query(
                "UPDATE playbooks SET archived_at = CASE WHEN $3 THEN now() END,
                    record_version = record_version + 1, updated_at = now() WHERE id = $1 AND user_id = $2",
            ).bind(id).bind(user).bind(archived).execute(&mut *conn).await.map_err(write_error)?;
        }
        Write::Create(mut input) | Write::Edit(_, mut input) => {
            let variation_updates = input.variations.clone();
            let existing = if create {
                vec![]
            } else {
                variations::list(conn, user, id).await?
            };
            let final_variations = variations::merge(existing, variation_updates.as_deref())?;
            variations::validate(&mut input, &final_variations)?;
            // Validation must consider existing variations when older callers omit that field.
            input.variations = Some(final_variations.clone());
            validate(&mut input)?;
            let statement = if create {
                "INSERT INTO playbooks(id,user_id,name,entry_rules,exit_rules,notes) VALUES($1,$2,$3,$4,$5,$6)"
            } else {
                "UPDATE playbooks SET name=$3,entry_rules=$4,exit_rules=$5,notes=$6,record_version=record_version+1,updated_at=now() WHERE id=$1 AND user_id=$2"
            };
            sqlx::query(statement)
                .bind(id)
                .bind(user)
                .bind(input.name)
                .bind(Json(input.entry_rules))
                .bind(Json(input.exit_rules))
                .bind(input.notes)
                .execute(&mut *conn)
                .await
                .map_err(write_error)?;
            if let Some(updates) = &variation_updates {
                variations::save(conn, user, id, updates).await?;
            }
            for (ids, kind) in [
                (input.edge_ids, "edge"),
                (input.entry_tactic_ids, "entry_tactic"),
            ] {
                let chosen = ids
                    .iter()
                    .map(uuid)
                    .collect::<Result<HashSet<_>>>()?
                    .into_iter()
                    .collect::<Vec<_>>();
                if chosen.len() > 30 {
                    return invalid("INVALID_LABEL", "Use at most 30 labels of each kind.");
                }
                let valid: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM journal_labels l
                     WHERE user_id = $1 AND id = ANY($2) AND kind = $3
                       AND (archived_at IS NULL OR EXISTS (
                         SELECT 1 FROM playbook_labels WHERE playbook_id = $4 AND label_id = l.id))",
                ).bind(user).bind(&chosen).bind(kind).bind(id).fetch_one(&mut *conn).await?;
                if usize::try_from(valid).ok() != Some(chosen.len()) {
                    return invalid("INVALID_LABEL", "A selected label is unavailable.");
                }
                sqlx::query("DELETE FROM playbook_labels WHERE playbook_id=$1 AND kind=$2")
                    .bind(id)
                    .bind(kind)
                    .execute(&mut *conn)
                    .await?;
                sqlx::query("INSERT INTO playbook_labels(user_id,playbook_id,label_id,kind) SELECT $1,$2,unnest($3::uuid[]),$4")
                    .bind(user).bind(id).bind(chosen).bind(kind).execute(&mut *conn).await?;
            }
        }
    }
    get(conn, user, id).await
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Enum, Serialize, Deserialize)]
pub enum RuleState {
    Followed,
    Broken,
    NotApplicable,
}
#[derive(Debug, Clone, SimpleObject, InputObject)]
#[graphql(input_name = "RuleAnswerInput")]
pub struct RuleAnswer {
    pub rule_id: ID,
    pub state: RuleState,
}
pub type Answers = BTreeMap<String, RuleState>;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Enum)]
pub enum PlaybookAction {
    Apply,
    Answer,
    Clear,
}

#[derive(Debug, Clone, InputObject)]
pub struct PlaybookChange {
    pub(crate) variation_id: Option<ID>,
    pub(crate) action: PlaybookAction,
    pub(crate) id: ID,
    pub(crate) version: Option<i32>,
    pub(crate) edge_ids: Option<Vec<ID>>,
    pub(crate) entry_tactic_ids: Option<Vec<ID>>,
    pub(crate) answers: Option<Vec<RuleAnswer>>,
}

#[derive(Debug, Clone, Copy, Default, SimpleObject, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleScore {
    pub total: i64,
    pub followed: i64,
    pub broken: i64,
    pub pending: i64,
    pub not_applicable: i64,
    pub ratio: Option<Decimal>,
}
impl RuleScore {
    pub fn score(rules: &[PlaybookRule], answers: &Answers) -> Self {
        let mut score = Self::default();
        for rule in rules {
            score.total += 1;
            match answers.get(&rule.id.0) {
                None => score.pending += 1,
                Some(RuleState::Followed) => score.followed += 1,
                Some(RuleState::Broken) => score.broken += 1,
                Some(RuleState::NotApplicable) => score.not_applicable += 1,
            }
        }
        score.finish()
    }
    pub fn combine(self, other: Self) -> Self {
        Self {
            total: self.total + other.total,
            followed: self.followed + other.followed,
            broken: self.broken + other.broken,
            pending: self.pending + other.pending,
            not_applicable: self.not_applicable + other.not_applicable,
            ratio: None,
        }
        .finish()
    }
    fn finish(mut self) -> Self {
        let applicable = self.followed + self.broken;
        self.ratio = (self.pending == 0 && applicable > 0)
            .then(|| (Decimal::from(self.followed) / Decimal::from(applicable)).round_dp(4));
        self
    }
}

#[derive(Clone, Debug, SimpleObject)]
pub struct PlaybookReview {
    pub snapshot: Playbook,
    pub answers: Vec<RuleAnswer>,
    pub entry: RuleScore,
    pub exit: RuleScore,
    pub overall: RuleScore,
}

pub async fn review(
    conn: &mut PgConnection,
    user: Uuid,
    id: Uuid,
    version: i32,
) -> Result<PlaybookReview> {
    let (Json(snapshot), Json(answers)) = sqlx::query_as::<_, (Json<Playbook>, Json<Answers>)>(
        "SELECT playbook_snapshot, playbook_answers FROM trade_annotations
         WHERE user_id = $1 AND id = $2 AND record_version = $3 AND playbook_id IS NOT NULL",
    )
    .bind(user)
    .bind(id)
    .bind(version)
    .fetch_optional(conn)
    .await?
    .ok_or(TradeError::Conflict)?;
    let entry = RuleScore::score(&snapshot.entry_rules, &answers);
    let exit = RuleScore::score(&snapshot.exit_rules, &answers);
    Ok(PlaybookReview {
        snapshot,
        entry,
        exit,
        overall: entry.combine(exit),
        answers: answers
            .into_iter()
            .map(|(id, state)| RuleAnswer {
                rule_id: ID(id),
                state,
            })
            .collect(),
    })
}

fn add_defaults(
    selected: &mut Vec<Uuid>,
    defaults: &[LabelRef],
    preview: Option<&[ID]>,
) -> Result<()> {
    let ids = defaults
        .iter()
        .filter(|l| !l.archived)
        .map(|l| uuid(&l.id))
        .collect::<Result<Vec<_>>>()?;
    let preview = preview
        .unwrap_or_default()
        .iter()
        .map(uuid)
        .collect::<Result<HashSet<_>>>()?;
    if preview.len() != ids.len() || !ids.iter().all(|id| preview.contains(id)) {
        return stale();
    }
    for id in ids {
        if !selected.contains(&id) {
            selected.push(id);
        }
    }
    if selected.len() > 30 {
        return invalid(
            "INVALID_LABEL",
            "Applying this playbook would exceed 30 labels of one kind.",
        );
    }
    Ok(())
}

fn validate_change(change: &PlaybookChange) -> Result<()> {
    let has_defaults = change.edge_ids.is_some() || change.entry_tactic_ids.is_some();
    let valid = match change.action {
        PlaybookAction::Apply => change.answers.is_none() && change.version.is_some(),
        PlaybookAction::Answer => !has_defaults && change.answers.is_some(),
        PlaybookAction::Clear => {
            !has_defaults
                && change.version.is_none()
                && change.answers.is_none()
                && change.variation_id.is_none()
        }
    };
    if valid {
        Ok(())
    } else {
        invalid("INVALID_PLAYBOOK", "Invalid playbook change.")
    }
}

fn stale<T>() -> Result<T> {
    invalid(
        "PLAYBOOK_CHANGED",
        "This playbook changed. Preview it again.",
    )
}

/// Called with the annotation and catalog locked. Ordinary edits never reapply defaults.
pub(super) async fn change(
    conn: &mut PgConnection,
    user: Uuid,
    annotation: Uuid,
    change: &PlaybookChange,
    chosen: &mut [(Vec<Uuid>, LabelKind)],
) -> Result<()> {
    validate_change(change)?;
    let id = uuid(&change.id)?;
    let current: Option<Uuid> =
        sqlx::query_scalar("SELECT playbook_id FROM trade_annotations WHERE id=$1 AND user_id=$2")
            .bind(annotation)
            .bind(user)
            .fetch_one(&mut *conn)
            .await?;
    let has_defaults = change.edge_ids.is_some() || change.entry_tactic_ids.is_some();
    match change.action {
        PlaybookAction::Apply | PlaybookAction::Clear => {
            let allowed:bool=sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM trade_annotations a JOIN trades t ON t.user_id=a.user_id AND t.id=a.trade_id
                WHERE a.id=$1 AND a.user_id=$2 AND t.parent_id IS NULL)"
            ).bind(annotation).bind(user).fetch_one(&mut *conn).await?;
            if !allowed {
                return invalid("INVALID_TRADE", "Apply a playbook to the whole trade.");
            }
            let p = assignment::prepare(conn, user, Some(annotation), change, chosen).await?;
            if p.unchanged {
                return Ok(());
            }
            let variation = p
                .snapshot
                .as_ref()
                .and_then(|b| b.variation.as_ref())
                .map(|v| uuid(&v.id))
                .transpose()?;
            let book_id = p.snapshot.as_ref().map(|b| uuid(&b.id)).transpose()?;
            sqlx::query("UPDATE trade_annotations SET playbook_id=$2,playbook_snapshot=$3,playbook_answers=CASE WHEN $2::uuid IS NULL THEN NULL ELSE '{}'::jsonb END,playbook_variation_id=$4,playbook_added_labels=$5 WHERE id=$1")
                .bind(annotation).bind(book_id).bind(p.snapshot.map(Json)).bind(variation).bind(p.provenance.map(Json)).execute(conn).await?;
        }
        PlaybookAction::Answer if !has_defaults && change.answers.is_some() => {
            if current != Some(id) {
                return Err(TradeError::Conflict);
            }
            let Json(snapshot) = sqlx::query_scalar::<_, Json<Playbook>>(
                "SELECT playbook_snapshot FROM trade_annotations WHERE id=$1",
            )
            .bind(annotation)
            .fetch_one(&mut *conn)
            .await?;
            if change
                .variation_id
                .as_ref()
                .is_some_and(|v| snapshot.variation.as_ref().map(|s| &s.id) != Some(v))
            {
                return Err(TradeError::Conflict);
            }
            if Some(snapshot.version) != change.version {
                return Err(TradeError::Conflict);
            }
            let mut answers = Answers::new();
            for answer in change.answers.iter().flatten() {
                if !snapshot
                    .entry_rules
                    .iter()
                    .chain(&snapshot.exit_rules)
                    .any(|r| r.id == answer.rule_id)
                    || answers
                        .insert(answer.rule_id.0.clone(), answer.state)
                        .is_some()
                {
                    return invalid("INVALID_RULE", "Unknown or repeated rule.");
                }
            }
            sqlx::query("UPDATE trade_annotations SET playbook_answers=$2 WHERE id=$1")
                .bind(annotation)
                .bind(Json(answers))
                .execute(conn)
                .await?;
        }
        _ => return invalid("INVALID_PLAYBOOK", "Invalid playbook change."),
    }
    Ok(())
}
pub(crate) async fn merge_provenance(
    conn: &mut PgConnection,
    user: Uuid,
    from: Uuid,
    into: Uuid,
) -> Result<()> {
    let rows=sqlx::query_as::<_,(Uuid,Json<assignment::AddedLabels>,bool)>(
        "SELECT a.id,a.playbook_added_labels,
            EXISTS(SELECT 1 FROM trade_annotation_labels x WHERE x.annotation_id=a.id AND x.label_id=$3)
         FROM trade_annotations a WHERE a.user_id=$1 AND a.playbook_added_labels IS NOT NULL
           AND EXISTS(SELECT 1 FROM trade_annotation_labels x WHERE x.annotation_id=a.id AND x.label_id=$2)"
    ).bind(user).bind(from).bind(into).fetch_all(&mut *conn).await?;
    for (key, Json(mut owned), target_exists) in rows {
        for ids in [&mut owned.edges, &mut owned.entry_tactics] {
            let source_owned = ids.contains(&from);
            let target_owned = ids.contains(&into);
            let independent = !source_owned || (target_exists && !target_owned);
            ids.retain(|id| *id != from && (!independent || *id != into));
            if source_owned && !independent && !ids.contains(&into) {
                ids.push(into);
            }
        }
        sqlx::query("UPDATE trade_annotations SET playbook_added_labels=$2 WHERE id=$1")
            .bind(key)
            .bind(Json(owned))
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}
