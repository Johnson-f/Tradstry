use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct Tactic {
    pub id: ID,
    pub label: LabelRef,
    pub position: i32,
    pub archived: bool,
    pub entry_rules: Vec<PlaybookRule>,
    pub exit_rules: Vec<PlaybookRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct Edge {
    pub id: ID,
    pub label: LabelRef,
    pub position: i32,
    pub archived: bool,
    pub entry_rules: Vec<PlaybookRule>,
    pub exit_rules: Vec<PlaybookRule>,
    pub tactics: Vec<Tactic>,
}

#[derive(Debug, Clone, InputObject)]
pub struct TacticInput {
    pub id: ID,
    pub label_id: ID,
    #[graphql(default)]
    pub archived: bool,
    #[graphql(default)]
    pub entry_rules: Vec<PlaybookRule>,
    #[graphql(default)]
    pub exit_rules: Vec<PlaybookRule>,
}

#[derive(Debug, Clone, InputObject)]
pub struct EdgeInput {
    pub id: ID,
    pub label_id: ID,
    #[graphql(default)]
    pub archived: bool,
    #[graphql(default)]
    pub entry_rules: Vec<PlaybookRule>,
    #[graphql(default)]
    pub exit_rules: Vec<PlaybookRule>,
    #[graphql(default)]
    pub tactics: Vec<TacticInput>,
}

impl From<&Tactic> for TacticInput {
    fn from(t: &Tactic) -> Self {
        Self {
            id: t.id.clone(),
            label_id: t.label.id.clone(),
            archived: t.archived,
            entry_rules: t.entry_rules.clone(),
            exit_rules: t.exit_rules.clone(),
        }
    }
}

impl From<&Edge> for EdgeInput {
    fn from(e: &Edge) -> Self {
        Self {
            id: e.id.clone(),
            label_id: e.label.id.clone(),
            archived: e.archived,
            entry_rules: e.entry_rules.clone(),
            exit_rules: e.exit_rules.clone(),
            tactics: e.tactics.iter().map(TacticInput::from).collect(),
        }
    }
}

#[derive(
    Debug, Clone, Default, Serialize, Deserialize, InputObject, SimpleObject, PartialEq, Eq,
)]
#[graphql(input_name = "PlaybookSelectionInput")]
pub struct Selection {
    pub edge_id: ID,
    pub tactic_ids: Vec<ID>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct SelectedTactic {
    pub id: ID,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct SelectedEdge {
    pub id: ID,
    pub name: String,
    pub tactics: Vec<SelectedTactic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct RuleGroup {
    pub name: String,
    pub edge_id: Option<ID>,
    pub tactic_id: Option<ID>,
    pub entry_rule_ids: Vec<ID>,
    pub exit_rule_ids: Vec<ID>,
}

pub(crate) fn selection_key(selections: &[Selection]) -> Result<BTreeMap<String, Vec<String>>> {
    let mut key = BTreeMap::new();
    for selection in selections {
        let edge = uuid(&selection.edge_id)?.to_string();
        let mut tactics = selection
            .tactic_ids
            .iter()
            .map(|id| uuid(id).map(|id| id.to_string()))
            .collect::<Result<Vec<_>>>()?;
        tactics.sort();
        if tactics.windows(2).any(|pair| pair[0] == pair[1]) || key.insert(edge, tactics).is_some()
        {
            return invalid(
                "INVALID_SELECTION",
                "Choose each edge and tactic only once.",
            );
        }
    }
    Ok(key)
}

pub(super) async fn list(conn: &mut PgConnection, user: Uuid, book: Uuid) -> Result<Vec<Edge>> {
    let rows = sqlx::query_scalar::<_, Json<Edge>>(
        "SELECT jsonb_build_object('id',e.id,'label',jsonb_build_object('id',l.id,'name',l.name,'kind',l.kind,'color',l.color,'archived',l.archived_at IS NOT NULL),
            'position',e.position,'archived',e.archived_at IS NOT NULL,'entry_rules',e.entry_rules,'exit_rules',e.exit_rules,
            'tactics',COALESCE((SELECT jsonb_agg(jsonb_build_object('id',t.id,'label',jsonb_build_object('id',tl.id,'name',tl.name,'kind',tl.kind,'color',tl.color,'archived',tl.archived_at IS NOT NULL),
                'position',t.position,'archived',t.archived_at IS NOT NULL,'entry_rules',t.entry_rules,'exit_rules',t.exit_rules) ORDER BY t.position,t.id)
                FROM playbook_tactics t JOIN journal_labels tl ON tl.id=t.label_id WHERE t.edge_id=e.id),'[]'))
         FROM playbook_edges e JOIN journal_labels l ON l.id=e.label_id
         WHERE e.user_id=$1 AND e.playbook_id=$2 ORDER BY e.position,e.id"
    ).bind(user).bind(book).fetch_all(conn).await?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

pub(super) fn validate(input: &mut PlaybookInput) -> Result<()> {
    let structure = input.structure.as_mut().expect("resolved structure");
    if structure.len() > 20 {
        return invalid("INVALID_STRUCTURE", "Use at most 20 edges in a playbook.");
    }
    if !structure.is_empty() && (!input.edge_ids.is_empty() || !input.entry_tactic_ids.is_empty()) {
        return invalid(
            "INVALID_STRUCTURE",
            "Choose labels within the edge and tactic cards.",
        );
    }
    let mut node_ids = HashSet::new();
    let mut rule_ids = input
        .entry_rules
        .iter()
        .chain(&input.exit_rules)
        .map(|r| uuid(&r.id))
        .collect::<Result<HashSet<_>>>()?;
    let mut edges = HashSet::new();
    let mut rules = |entry: &mut Vec<PlaybookRule>, exit: &mut Vec<PlaybookRule>| -> Result<()> {
        for section in [entry, exit] {
            if section.len() > 50 {
                return invalid("INVALID_RULE", "Use at most 50 rules per section.");
            }
            for rule in section {
                rule.text = rule.text.trim().to_owned();
                if !(1..=500).contains(&rule.text.chars().count())
                    || !rule_ids.insert(uuid(&rule.id)?)
                {
                    return invalid(
                        "INVALID_RULE",
                        "Use unique rule IDs and 1–500 characters per rule.",
                    );
                }
            }
        }
        Ok(())
    };
    for edge in structure {
        if !node_ids.insert(uuid(&edge.id)?)
            || (!edge.archived && !edges.insert(uuid(&edge.label_id)?))
        {
            return invalid(
                "INVALID_STRUCTURE",
                "Use each active edge once and keep card IDs unique.",
            );
        }
        rules(&mut edge.entry_rules, &mut edge.exit_rules)?;
        if edge.tactics.len() > 20 {
            return invalid("INVALID_STRUCTURE", "Use at most 20 tactics per edge.");
        }
        let mut tactics = HashSet::new();
        for tactic in &mut edge.tactics {
            if !node_ids.insert(uuid(&tactic.id)?)
                || (!tactic.archived && !tactics.insert(uuid(&tactic.label_id)?))
            {
                return invalid(
                    "INVALID_STRUCTURE",
                    "Use each active tactic once per edge and keep card IDs unique.",
                );
            }
            rules(&mut tactic.entry_rules, &mut tactic.exit_rules)?;
            if !edge.archived
                && !tactic.archived
                && (input.entry_rules.len() + edge.entry_rules.len() + tactic.entry_rules.len()
                    > 50
                    || input.exit_rules.len() + edge.exit_rules.len() + tactic.exit_rules.len()
                        > 50)
            {
                return invalid(
                    "INVALID_RULE",
                    "A tactic can have at most 50 entry and 50 exit rules, including shared rules.",
                );
            }
        }
        if !edge.archived
            && (input.entry_rules.len() + edge.entry_rules.len() > 50
                || input.exit_rules.len() + edge.exit_rules.len() > 50)
        {
            return invalid(
                "INVALID_RULE",
                "An edge can have at most 50 shared entry and 50 shared exit rules, including playbook rules.",
            );
        }
    }
    Ok(())
}

pub(super) async fn save(
    conn: &mut PgConnection,
    user: Uuid,
    book: Uuid,
    edges: &[EdgeInput],
    old: &[Edge],
) -> Result<()> {
    for (ids, kind, retained) in [
        (
            edges.iter().map(|e| &e.label_id).collect::<Vec<_>>(),
            "edge",
            old.iter().map(|e| &e.label.id).collect::<Vec<_>>(),
        ),
        (
            edges
                .iter()
                .flat_map(|e| e.tactics.iter().map(|t| &t.label_id))
                .collect(),
            "entry_tactic",
            old.iter()
                .flat_map(|e| e.tactics.iter().map(|t| &t.label.id))
                .collect(),
        ),
    ] {
        let wanted = ids
            .into_iter()
            .map(uuid)
            .collect::<Result<HashSet<_>>>()?
            .into_iter()
            .collect::<Vec<_>>();
        let retained = retained.into_iter().map(uuid).collect::<Result<Vec<_>>>()?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM journal_labels WHERE user_id=$1 AND kind=$2 AND id=ANY($3) AND (archived_at IS NULL OR id=ANY($4))")
            .bind(user).bind(kind).bind(&wanted).bind(retained).fetch_one(&mut *conn).await?;
        if count as usize != wanted.len() {
            return invalid("INVALID_LABEL", "An edge or tactic label is unavailable.");
        }
    }
    sqlx::query("DELETE FROM playbook_edges WHERE user_id=$1 AND playbook_id=$2")
        .bind(user)
        .bind(book)
        .execute(&mut *conn)
        .await?;
    for (position, edge) in edges.iter().enumerate() {
        sqlx::query("INSERT INTO playbook_edges(id,user_id,playbook_id,label_id,position,archived_at,entry_rules,exit_rules) VALUES($1,$2,$3,$4,$5,CASE WHEN $6 THEN now() END,$7,$8)")
            .bind(uuid(&edge.id)?).bind(user).bind(book).bind(uuid(&edge.label_id)?).bind(position as i32).bind(edge.archived).bind(Json(&edge.entry_rules)).bind(Json(&edge.exit_rules)).execute(&mut *conn).await.map_err(write_error)?;
        for (position, tactic) in edge.tactics.iter().enumerate() {
            sqlx::query("INSERT INTO playbook_tactics(id,user_id,playbook_id,edge_id,label_id,position,archived_at,entry_rules,exit_rules) VALUES($1,$2,$3,$4,$5,$6,CASE WHEN $7 THEN now() END,$8,$9)")
                .bind(uuid(&tactic.id)?).bind(user).bind(book).bind(uuid(&edge.id)?).bind(uuid(&tactic.label_id)?).bind(position as i32).bind(tactic.archived).bind(Json(&tactic.entry_rules)).bind(Json(&tactic.exit_rules)).execute(&mut *conn).await.map_err(write_error)?;
        }
    }
    Ok(())
}
