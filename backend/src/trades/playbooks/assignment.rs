use super::super::{read, rebuild};
use super::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct AddedLabels {
    pub edges: Vec<Uuid>,
    pub entry_tactics: Vec<Uuid>,
}

#[derive(Clone, Debug, SimpleObject)]
pub struct AssignmentPreview {
    pub snapshot: Option<Playbook>,
    pub added_labels: Vec<LabelRef>,
    pub removed_labels: Vec<LabelRef>,
    pub retained_legacy_labels: Vec<LabelRef>,
    pub answers_to_clear: i64,
    pub unchanged: bool,
    pub annotation_version: Option<i32>,
    pub definition_version: Option<i32>,
    #[graphql(skip)]
    pub(crate) provenance: Option<AddedLabels>,
}

#[derive(sqlx::FromRow)]
struct Applied {
    playbook_id: Option<Uuid>,
    playbook_snapshot: Option<Json<Playbook>>,
    playbook_answers: Option<Json<Answers>>,
    playbook_added_labels: Option<Json<AddedLabels>>,
}
pub(crate) fn effective(mut book: Playbook, wanted: Option<&ID>) -> Result<Playbook> {
    if book.variations.is_empty() {
        if wanted.is_some() {
            return invalid("INVALID_VARIATION", "This playbook has no variations.");
        }
    } else {
        let active = book
            .variations
            .iter()
            .filter(|v| !v.archived)
            .collect::<Vec<_>>();
        let selected = match wanted {
            Some(key) => active
                .iter()
                .find(|v| v.id == *key)
                .copied()
                .ok_or_else(|| {
                    TradeError::Invalid(
                        "INVALID_VARIATION",
                        "Choose an active variation from this playbook.".into(),
                    )
                })?,
            None if active.len() == 1 => active[0],
            _ => {
                return invalid(
                    "VARIATION_REQUIRED",
                    format!(
                        "Choose a variation: {}.",
                        active
                            .iter()
                            .map(|v| format!("{} ({})", v.name, v.id.0))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
        };
        book.variation = Some(VariationRef {
            id: selected.id.clone(),
            name: selected.name.clone(),
        });
        book.edges = selected.edges.clone();
        book.entry_tactics = selected.entry_tactics.clone();
        book.shared_entry_rule_ids = book.entry_rules.iter().map(|r| r.id.clone()).collect();
        book.shared_exit_rule_ids = book.exit_rules.iter().map(|r| r.id.clone()).collect();
        book.entry_rules.extend(selected.entry_rules.clone());
        book.exit_rules.extend(selected.exit_rules.clone());
    }
    book.variations.clear();
    book.format_version = 2;
    Ok(book)
}

async fn refs(conn: &mut PgConnection, user: Uuid, ids: &[Uuid]) -> Result<Vec<LabelRef>> {
    let rows=sqlx::query_scalar::<_,Json<LabelRef>>(
        "SELECT jsonb_build_object('id',id,'kind',kind,'name',name,'color',color,'archived',archived_at IS NOT NULL)
         FROM journal_labels WHERE user_id=$1 AND id=ANY($2) ORDER BY kind,position,lower(name),id"
    ).bind(user).bind(ids).fetch_all(conn).await?;
    Ok(rows.into_iter().map(|j| j.0).collect())
}

pub(super) async fn prepare(
    conn: &mut PgConnection,
    user: Uuid,
    annotation: Option<Uuid>,
    change: &PlaybookChange,
    chosen: &mut [(Vec<Uuid>, LabelKind)],
) -> Result<AssignmentPreview> {
    let current = if let Some(key) = annotation {
        Some(sqlx::query_as::<_,Applied>("SELECT playbook_id,playbook_snapshot,playbook_answers,playbook_added_labels FROM trade_annotations WHERE id=$1 AND user_id=$2")
            .bind(key).bind(user).fetch_one(&mut *conn).await?)
    } else {
        None
    };
    let old = current.as_ref().and_then(|c| c.playbook_snapshot.as_ref());
    let id = uuid(&change.id)?;
    let original = chosen
        .iter()
        .flat_map(|(ids, _)| ids.iter().copied())
        .collect::<Vec<_>>();
    let snapshot = match change.action {
        PlaybookAction::Clear => {
            if current.as_ref().and_then(|c| c.playbook_id) != Some(id) {
                return Err(TradeError::Conflict);
            }
            None
        }
        PlaybookAction::Apply => {
            // An explicit same-choice request does not reload an archived or changed definition.
            if let Some(old) = old
                && old.id == change.id
                && old.variation.as_ref().map(|v| &v.id) == change.variation_id.as_ref()
                && old.variation.is_some()
            {
                Some(old.0.clone())
            } else {
                let book = get(conn, user, id).await?;
                let applied = effective(book.clone(), change.variation_id.as_ref())?;
                if let Some(old) = old
                    && old.id == change.id
                    && old.variation.as_ref().map(|v| &v.id)
                        == applied.variation.as_ref().map(|v| &v.id)
                {
                    Some(old.0.clone())
                } else {
                    if book.archived || Some(book.version) != change.version {
                        return stale();
                    }
                    Some(applied)
                }
            }
        }
        _ => return invalid("INVALID_PLAYBOOK", "Preview apply or clear."),
    };
    let unchanged = matches!((old,&snapshot),(Some(a),Some(b)) if a.id==b.id && a.variation.as_ref().map(|v|&v.id)==b.variation.as_ref().map(|v|&v.id));
    let old_provenance = current
        .as_ref()
        .and_then(|c| c.playbook_added_labels.as_ref());
    if unchanged {
        return Ok(AssignmentPreview {
            definition_version: snapshot.as_ref().map(|b| b.version),
            snapshot,
            added_labels: vec![],
            removed_labels: vec![],
            retained_legacy_labels: vec![],
            answers_to_clear: 0,
            unchanged: true,
            annotation_version: None,
            provenance: old_provenance.map(|p| p.0.clone()),
        });
    }
    let legacy = old.is_some() && old_provenance.is_none();
    let mut added = AddedLabels::default();
    for (ids, kind) in chosen.iter_mut() {
        let (owned, record, labels, preview) = match kind {
            LabelKind::Edge => (
                old_provenance.map(|p| &p.edges),
                &mut added.edges,
                snapshot.as_ref().map(|b| &b.edges),
                change.edge_ids.as_deref(),
            ),
            LabelKind::EntryTactic => (
                old_provenance.map(|p| &p.entry_tactics),
                &mut added.entry_tactics,
                snapshot.as_ref().map(|b| &b.entry_tactics),
                change.entry_tactic_ids.as_deref(),
            ),
            _ => continue,
        };
        if let Some(owned) = owned {
            ids.retain(|id| !owned.contains(id));
        }
        let independent = ids.clone();
        if let Some(labels) = labels {
            add_defaults(ids, labels, preview)?;
            record.extend(ids.iter().filter(|id| !independent.contains(id)).copied());
        }
    }
    let final_ids = chosen
        .iter()
        .flat_map(|(ids, _)| ids.iter().copied())
        .collect::<Vec<_>>();
    let new = final_ids
        .iter()
        .filter(|id| !original.contains(id))
        .copied()
        .collect::<Vec<_>>();
    let removed = original
        .iter()
        .filter(|id| !final_ids.contains(id))
        .copied()
        .collect::<Vec<_>>();
    let provenance = snapshot.as_ref().map(|_| added);
    Ok(AssignmentPreview {
        definition_version: snapshot.as_ref().map(|b| b.version),
        snapshot,
        added_labels: refs(conn, user, &new).await?,
        removed_labels: refs(conn, user, &removed).await?,
        retained_legacy_labels: if legacy {
            refs(conn, user, &original)
                .await?
                .into_iter()
                .filter(|l| matches!(l.kind, LabelKind::Edge | LabelKind::EntryTactic))
                .collect()
        } else {
            vec![]
        },
        answers_to_clear: current
            .as_ref()
            .and_then(|c| c.playbook_answers.as_ref())
            .map_or(0, |a| a.len() as i64),
        unchanged: false,
        annotation_version: None,
        provenance,
    })
}

pub async fn preview(
    pool: &PgPool,
    user: Uuid,
    workspace: Uuid,
    trade: &str,
    version: Option<i32>,
    change: &PlaybookChange,
) -> Result<AssignmentPreview> {
    let mut tx = pool.begin().await?;
    rebuild::lock(&mut tx, user).await?;
    labels::lock(&mut tx, user).await?;
    let row = read::trade(&mut *tx, user, workspace, trade)
        .await?
        .ok_or(TradeError::NotFound)?;
    if row.parent_id.is_some() {
        return invalid("INVALID_TRADE", "Choose the whole trade.");
    }
    if row.annotation_version != version {
        return Err(TradeError::Conflict);
    }
    validate_change(change)?;
    let ids = |ls: &[LabelRef]| ls.iter().map(|l| uuid(&l.id)).collect::<Result<Vec<_>>>();
    let mut chosen = [
        (ids(&row.edges)?, LabelKind::Edge),
        (ids(&row.entry_tactics)?, LabelKind::EntryTactic),
    ];
    let mut result = prepare(&mut tx, user, row.annotation_id, change, &mut chosen).await?;
    result.annotation_version = version;
    tx.rollback().await?;
    Ok(result)
}
