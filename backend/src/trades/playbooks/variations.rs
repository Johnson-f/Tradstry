use super::*;
use async_graphql::InputObject;

#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct VariationRef {
    pub id: ID,
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, SimpleObject)]
pub struct Variation {
    pub id: ID,
    pub name: String,
    pub position: i32,
    pub archived: bool,
    pub edges: Vec<LabelRef>,
    pub entry_tactics: Vec<LabelRef>,
    pub entry_rules: Vec<PlaybookRule>,
    pub exit_rules: Vec<PlaybookRule>,
}
#[derive(Debug, Clone, InputObject)]
pub struct VariationInput {
    pub id: ID,
    #[graphql(default)]
    pub create: bool,
    pub name: String,
    pub position: Option<i32>,
    #[graphql(default)]
    pub archived: bool,
    #[graphql(default)]
    pub edge_ids: Vec<ID>,
    #[graphql(default)]
    pub entry_tactic_ids: Vec<ID>,
    #[graphql(default)]
    pub entry_rules: Vec<PlaybookRule>,
    #[graphql(default)]
    pub exit_rules: Vec<PlaybookRule>,
}
impl From<&Variation> for VariationInput {
    fn from(v: &Variation) -> Self {
        Self {
            id: v.id.clone(),
            create: false,
            name: v.name.clone(),
            position: Some(v.position),
            archived: v.archived,
            edge_ids: v.edges.iter().map(|l| l.id.clone()).collect(),
            entry_tactic_ids: v.entry_tactics.iter().map(|l| l.id.clone()).collect(),
            entry_rules: v.entry_rules.clone(),
            exit_rules: v.exit_rules.clone(),
        }
    }
}
pub(super) async fn list(
    conn: &mut PgConnection,
    user: Uuid,
    book: Uuid,
) -> Result<Vec<Variation>> {
    let rows=sqlx::query_scalar::<_,Json<Variation>>(
        "SELECT jsonb_build_object(
            'id',v.id,'name',v.name,'position',v.position,'archived',v.archived_at IS NOT NULL,
            'entry_rules',v.entry_rules,'exit_rules',v.exit_rules,
            'edges',COALESCE(labels.edges,'[]'),'entry_tactics',COALESCE(labels.tactics,'[]'))
         FROM playbook_variations v LEFT JOIN LATERAL (
            SELECT jsonb_agg(jsonb_build_object('id',l.id,'name',l.name,'kind',l.kind,'color',l.color,'archived',l.archived_at IS NOT NULL)
                ORDER BY l.position,lower(l.name),l.id) FILTER (WHERE x.kind='edge') AS edges,
                jsonb_agg(jsonb_build_object('id',l.id,'name',l.name,'kind',l.kind,'color',l.color,'archived',l.archived_at IS NOT NULL)
                ORDER BY l.position,lower(l.name),l.id) FILTER (WHERE x.kind='entry_tactic') AS tactics
            FROM playbook_variation_labels x JOIN journal_labels l ON l.id=x.label_id
            WHERE x.variation_id=v.id
         ) labels ON true
         WHERE v.user_id=$1 AND v.playbook_id=$2 ORDER BY v.position,v.id"
    ).bind(user).bind(book).fetch_all(conn).await?;
    Ok(rows.into_iter().map(|j| j.0).collect())
}
pub(super) fn merge(
    existing: Vec<Variation>,
    updates: Option<&[VariationInput]>,
) -> Result<Vec<VariationInput>> {
    let mut result = existing
        .iter()
        .map(VariationInput::from)
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    for update in updates.into_iter().flatten() {
        let key = uuid(&update.id)?;
        if !seen.insert(key) {
            return invalid("INVALID_VARIATION", "Update a variation only once.");
        }
        let old = result.iter().position(|v| v.id == update.id);
        match (old, update.create) {
            (Some(i), false) => result[i] = update.clone(),
            (None, true) => result.push(update.clone()),
            _ => {
                return invalid(
                    "INVALID_VARIATION",
                    "Use a known variation ID, or mark a new variation as create.",
                );
            }
        }
    }
    if result.len() > 20 {
        return invalid(
            "INVALID_VARIATION",
            "Use at most 20 variations per playbook.",
        );
    }
    Ok(result)
}
pub(super) fn validate(input: &mut PlaybookInput, variations: &[VariationInput]) -> Result<()> {
    if !variations.is_empty() && (!input.edge_ids.is_empty() || !input.entry_tactic_ids.is_empty())
    {
        return invalid(
            "INVALID_VARIATION",
            "Move the base labels into the first variation.",
        );
    }
    let mut rules = HashSet::new();
    for r in input.entry_rules.iter().chain(&input.exit_rules) {
        if !rules.insert(uuid(&r.id)?) {
            return invalid("INVALID_RULE", "Keep rule IDs unique within the playbook.");
        }
    }
    let mut names = HashSet::new();
    for v in variations {
        uuid(&v.id)?;
        let name = v.name.trim();
        if !(1..=100).contains(&name.chars().count())
            || (!v.archived && !names.insert(name.to_lowercase()))
        {
            return invalid(
                "INVALID_VARIATION",
                "Use a unique active variation name of 1–100 characters.",
            );
        }
        for section in [&v.entry_rules, &v.exit_rules] {
            if section.len() > 50 {
                return invalid("INVALID_VARIATION", "A section can have at most 50 rules.");
            }
            for rule in section {
                if !rules.insert(uuid(&rule.id)?)
                    || !(1..=500).contains(&rule.text.trim().chars().count())
                {
                    return invalid(
                        "INVALID_RULE",
                        "Use unique rule IDs and 1–500 characters per rule.",
                    );
                }
            }
        }
        if !v.archived
            && (input.entry_rules.len() + v.entry_rules.len() > 50
                || input.exit_rules.len() + v.exit_rules.len() > 50
                || input.entry_rules.len()
                    + input.exit_rules.len()
                    + v.entry_rules.len()
                    + v.exit_rules.len()
                    == 0)
        {
            return invalid(
                "INVALID_VARIATION",
                "Each active variation needs at least one effective rule and at most 50 per section, including shared rules.",
            );
        }
        for ids in [&v.edge_ids, &v.entry_tactic_ids] {
            let unique = ids.iter().map(uuid).collect::<Result<HashSet<_>>>()?;
            if unique.len() != ids.len() || unique.len() > 30 {
                return invalid(
                    "INVALID_LABEL",
                    "Use up to 30 distinct labels of each kind.",
                );
            }
        }
    }
    Ok(())
}
pub(super) async fn save(
    conn: &mut PgConnection,
    user: Uuid,
    book: Uuid,
    updates: &[VariationInput],
) -> Result<()> {
    // Release name claims inside this transaction so swapping two names is valid.
    let ids = updates
        .iter()
        .map(|v| uuid(&v.id))
        .collect::<Result<Vec<_>>>()?;
    sqlx::query("UPDATE playbook_variations SET archived_at=COALESCE(archived_at,now()) WHERE user_id=$1 AND playbook_id=$2 AND id=ANY($3)")
        .bind(user).bind(book).bind(&ids).execute(&mut *conn).await?;
    for (i, v) in updates.iter().enumerate() {
        let key = uuid(&v.id)?;
        let clean = |list: &[PlaybookRule]| {
            list.iter()
                .map(|r| PlaybookRule {
                    id: r.id.clone(),
                    text: r.text.trim().to_owned(),
                })
                .collect::<Vec<_>>()
        };
        let statement = if v.create {
            "INSERT INTO playbook_variations(id,user_id,playbook_id,name,position,archived_at,entry_rules,exit_rules)
             VALUES($1,$2,$3,$4,$5,CASE WHEN $6 THEN now() END,$7,$8)"
        } else {
            "UPDATE playbook_variations SET name=$4,position=COALESCE($5,position),
            archived_at=CASE WHEN $6 THEN now() END,entry_rules=$7,exit_rules=$8 WHERE id=$1 AND user_id=$2 AND playbook_id=$3"
        };
        sqlx::query(statement)
            .bind(key)
            .bind(user)
            .bind(book)
            .bind(v.name.trim())
            .bind(v.position.or_else(|| v.create.then_some(i as i32)))
            .bind(v.archived)
            .bind(Json(clean(&v.entry_rules)))
            .bind(Json(clean(&v.exit_rules)))
            .execute(&mut *conn)
            .await
            .map_err(write_error)?;
        for (ids, kind) in [(&v.edge_ids, "edge"), (&v.entry_tactic_ids, "entry_tactic")] {
            let ids = ids.iter().map(uuid).collect::<Result<Vec<_>>>()?;
            let count:i64=sqlx::query_scalar(
                "SELECT count(*) FROM journal_labels l WHERE user_id=$1 AND id=ANY($2) AND kind=$3
                AND (archived_at IS NULL OR EXISTS(SELECT 1 FROM playbook_variation_labels WHERE variation_id=$4 AND label_id=l.id)
                    OR EXISTS(SELECT 1 FROM playbook_labels WHERE playbook_id=$5 AND label_id=l.id))"
            ).bind(user).bind(&ids).bind(kind).bind(key).bind(book).fetch_one(&mut *conn).await?;
            if count != ids.len() as i64 {
                return invalid("INVALID_LABEL", "A variation label is unavailable.");
            }
            sqlx::query("DELETE FROM playbook_variation_labels WHERE variation_id=$1 AND kind=$2")
                .bind(key)
                .bind(kind)
                .execute(&mut *conn)
                .await?;
            sqlx::query("INSERT INTO playbook_variation_labels(user_id,playbook_id,variation_id,label_id,kind) SELECT $1,$2,$3,unnest($4::uuid[]),$5")
                .bind(user).bind(book).bind(key).bind(ids).bind(kind).execute(&mut *conn).await?;
        }
    }
    Ok(())
}
