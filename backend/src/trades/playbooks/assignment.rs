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
pub(crate) fn effective(mut book: Playbook, selections: &[Selection]) -> Result<Playbook> {
    let wanted = selection_key(selections)?;
    book.shared_entry_rule_ids = book.entry_rules.iter().map(|r| r.id.clone()).collect();
    book.shared_exit_rule_ids = book.exit_rules.iter().map(|r| r.id.clone()).collect();
    book.rule_groups = vec![RuleGroup {
        name: book.name.clone(),
        edge_id: None,
        tactic_id: None,
        entry_rule_ids: book.shared_entry_rule_ids.clone(),
        exit_rule_ids: book.shared_exit_rule_ids.clone(),
    }];
    book.selections.clear();
    book.selected_edges.clear();
    if book.structure.is_empty() {
        if !wanted.is_empty() {
            return invalid("INVALID_SELECTION", "This playbook has no edge cards.");
        }
    } else {
        if wanted.is_empty() {
            return invalid(
                "SELECTION_REQUIRED",
                "Choose the edges and entry tactics used, then read their combined checklist.",
            );
        }
        for (edge_id, tactics) in &wanted {
            let Some(edge) = book
                .structure
                .iter()
                .find(|e| e.id.0 == *edge_id && !e.archived && !e.label.archived)
            else {
                return invalid(
                    "INVALID_SELECTION",
                    "Choose an active edge from this playbook.",
                );
            };
            if tactics.is_empty()
                && edge
                    .tactics
                    .iter()
                    .any(|t| !t.archived && !t.label.archived)
            {
                return invalid(
                    "SELECTION_REQUIRED",
                    format!("Which entry tactics did you use for {}?", edge.label.name),
                );
            }
            if tactics.iter().any(|id| {
                !edge
                    .tactics
                    .iter()
                    .any(|t| t.id.0 == *id && !t.archived && !t.label.archived)
            }) {
                return invalid(
                    "INVALID_SELECTION",
                    "Choose active tactics within their selected edge.",
                );
            }
            let shared = book.entry_rules.len()
                + book.exit_rules.len()
                + edge.entry_rules.len()
                + edge.exit_rules.len();
            if shared == 0
                && (tactics.is_empty()
                    || edge.tactics.iter().any(|t| {
                        tactics.contains(&t.id.0)
                            && t.entry_rules.is_empty()
                            && t.exit_rules.is_empty()
                    }))
            {
                return invalid(
                    "INVALID_SELECTION",
                    "Add rules for each selected edge and tactic, or shared rules, before assigning this checklist.",
                );
            }
        }
        book.edges.clear();
        book.entry_tactics.clear();
        for edge in &book.structure {
            let Some(wanted_tactics) = wanted.get(&edge.id.0) else {
                continue;
            };
            let selected = edge
                .tactics
                .iter()
                .filter(|t| wanted_tactics.contains(&t.id.0))
                .collect::<Vec<_>>();
            book.edges.push(edge.label.clone());
            book.entry_rules.extend(edge.entry_rules.clone());
            book.exit_rules.extend(edge.exit_rules.clone());
            book.rule_groups.push(RuleGroup {
                name: edge.label.name.clone(),
                edge_id: Some(edge.id.clone()),
                tactic_id: None,
                entry_rule_ids: edge.entry_rules.iter().map(|r| r.id.clone()).collect(),
                exit_rule_ids: edge.exit_rules.iter().map(|r| r.id.clone()).collect(),
            });
            book.selections.push(Selection {
                edge_id: edge.id.clone(),
                tactic_ids: selected.iter().map(|t| t.id.clone()).collect(),
            });
            book.selected_edges.push(SelectedEdge {
                id: edge.id.clone(),
                name: edge.label.name.clone(),
                tactics: selected
                    .iter()
                    .map(|t| SelectedTactic {
                        id: t.id.clone(),
                        name: t.label.name.clone(),
                    })
                    .collect(),
            });
            for tactic in selected {
                if !book.entry_tactics.iter().any(|l| l.id == tactic.label.id) {
                    book.entry_tactics.push(tactic.label.clone());
                }
                book.entry_rules.extend(tactic.entry_rules.clone());
                book.exit_rules.extend(tactic.exit_rules.clone());
                book.rule_groups.push(RuleGroup {
                    name: tactic.label.name.clone(),
                    edge_id: Some(edge.id.clone()),
                    tactic_id: Some(tactic.id.clone()),
                    entry_rule_ids: tactic.entry_rules.iter().map(|r| r.id.clone()).collect(),
                    exit_rule_ids: tactic.exit_rules.iter().map(|r| r.id.clone()).collect(),
                });
            }
        }
    }
    if book.entry_rules.len() > 50 || book.exit_rules.len() > 50 {
        return invalid(
            "INVALID_SELECTION",
            "The selected checklist can contain at most 50 entry and 50 exit rules, including shared rules.",
        );
    }
    if book.entry_rules.is_empty() && book.exit_rules.is_empty() {
        return invalid(
            "INVALID_SELECTION",
            "The selected checklist needs at least one rule.",
        );
    }
    book.structure.clear();
    book.format_version = 3;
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
            // An explicit same-choice request keeps the saved rules even after cards are deleted.
            if let Some(old) = old
                && old.id == change.id
                && let Some(selected) = &change.selections
                && selection_key(&old.selections)? == selection_key(selected)?
            {
                Some(old.0.clone())
            } else {
                let book = get(conn, user, id).await?;
                let applied = effective(
                    book.clone(),
                    change.selections.as_deref().unwrap_or_default(),
                )?;
                if let Some(old) = old
                    && old.id == change.id
                    && selection_key(&old.selections)? == selection_key(&applied.selections)?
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
    let unchanged = match (old, &snapshot) {
        (Some(a), Some(b)) => {
            a.id == b.id && selection_key(&a.selections)? == selection_key(&b.selections)?
        }
        _ => false,
    };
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
