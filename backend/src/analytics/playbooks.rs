use async_graphql::{ID, SimpleObject};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, types::Json};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

use super::{Outcome, common::ratio, load::ELIGIBLE, outcome};
use crate::trades::{
    measure::money,
    playbooks::{Answers, PlaybookRule, RuleGroup, RuleScore, SelectedEdge},
};

#[derive(SimpleObject, Default)]
pub struct PlaybookStats {
    edges: Vec<SetupStats>,
    playbook_id: ID,
    closed: i64,
    wins: i64,
    losses: i64,
    breakeven: i64,
    net: Decimal,
    win_rate: Option<Decimal>,
    entry: RuleScore,
    exit: RuleScore,
    overall: RuleScore,
    entry_trades: i64,
    exit_trades: i64,
    overall_trades: i64,
}

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, schemars::JsonSchema, Ord, PartialOrd, Eq, PartialEq,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Adherence {
    AllFollowed,
    WithBreak,
    Pending,
    AllSkipped,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Metric {
    WinRate,
    Net,
    AverageNet,
}

#[derive(Default, Serialize, SimpleObject)]
#[serde(rename_all = "camelCase")]
pub struct Performance {
    pub closed: i64,
    wins: i64,
    losses: i64,
    breakeven: i64,
    net: Decimal,
    win_rate: Option<Decimal>,
    average_net: Option<Decimal>,
}
impl Performance {
    fn record(&mut self, net: Decimal, band: Decimal) {
        self.closed += 1;
        self.net += net;
        match outcome(net, band) {
            Outcome::Win => self.wins += 1,
            Outcome::Loss => self.losses += 1,
            Outcome::Even => self.breakeven += 1,
        }
    }
    fn finish(&mut self) {
        self.win_rate = ratio(self.wins.into(), (self.wins + self.losses).into());
        self.average_net = (self.closed > 0).then(|| money(self.net / Decimal::from(self.closed)));
        self.net = money(self.net);
    }
    pub fn metric(&self, metric: Metric) -> Option<Decimal> {
        match metric {
            Metric::WinRate => self.win_rate,
            Metric::Net => Some(self.net),
            Metric::AverageNet => self.average_net,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleHistory {
    edge_id: Option<String>,
    tactic_id: Option<String>,
    origin: &'static str,
    version: i32,
    section: &'static str,
    rule_id: String,
    text: String,
    score: RuleScore,
    applicable: i64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Group {
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "group_values"
    )]
    pub edges: BTreeMap<String, Group>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "group_values"
    )]
    pub tactics: BTreeMap<String, Group>,
    pub edge_id: Option<Uuid>,
    pub tactic_id: Option<Uuid>,
    pub playbook_id: Uuid,
    pub name: String,
    archived: bool,
    #[serde(flatten)]
    pub totals: Performance,
    pub adherence: BTreeMap<Adherence, Performance>,
    entry: RuleScore,
    exit: RuleScore,
    overall: RuleScore,
    entry_trades: i64,
    exit_trades: i64,
    overall_trades: i64,
    rules: Vec<RuleHistory>,
}
fn group_values<S: serde::Serializer>(
    values: &BTreeMap<String, Group>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(values.values())
}

#[derive(SimpleObject)]
pub struct SetupStats {
    edge_id: Option<ID>,
    tactic_id: Option<ID>,
    name: String,
    archived: bool,
    performance: Performance,
    entry: RuleScore,
    exit: RuleScore,
    overall: RuleScore,
    entry_trades: i64,
    exit_trades: i64,
    overall_trades: i64,
    tactics: Vec<SetupStats>,
}
impl From<Group> for SetupStats {
    fn from(group: Group) -> Self {
        Self {
            edge_id: group.edge_id.map(|id| ID(id.to_string())),
            tactic_id: group.tactic_id.map(|id| ID(id.to_string())),
            name: group.name,
            archived: group.archived,
            performance: group.totals,
            entry: group.entry,
            exit: group.exit,
            overall: group.overall,
            entry_trades: group.entry_trades,
            exit_trades: group.exit_trades,
            overall_trades: group.overall_trades,
            tactics: group.tactics.into_values().map(Self::from).collect(),
        }
    }
}
impl Group {
    pub fn view(&self, edge: Option<&str>, tactic: Option<&str>) -> Option<&Self> {
        let group = match edge {
            None => self,
            Some(key) => self.edges.get(key)?,
        };
        match tactic {
            None => Some(group),
            Some(key) => group.tactics.get(key),
        }
    }
    fn record(&mut self, net: Decimal, band: Decimal, entry: RuleScore, exit: RuleScore) {
        self.totals.record(net, band);
        let overall = entry.combine(exit);
        include(&mut self.entry, &mut self.entry_trades, entry);
        include(&mut self.exit, &mut self.exit_trades, exit);
        include(&mut self.overall, &mut self.overall_trades, overall);
        let bucket = if overall.pending > 0 {
            Adherence::Pending
        } else if overall.broken > 0 {
            Adherence::WithBreak
        } else if overall.followed > 0 {
            Adherence::AllFollowed
        } else {
            Adherence::AllSkipped
        };
        self.adherence.entry(bucket).or_default().record(net, band);
    }
    fn finish(&mut self) {
        self.totals.finish();
        for key in [
            Adherence::AllFollowed,
            Adherence::WithBreak,
            Adherence::Pending,
            Adherence::AllSkipped,
        ] {
            self.adherence.entry(key).or_default().finish();
        }
        for child in self.edges.values_mut().chain(self.tactics.values_mut()) {
            child.finish();
        }
    }
    pub fn selected(&self, filter: Option<Adherence>) -> &Performance {
        match filter {
            Some(value) => &self.adherence[&value],
            None => &self.totals,
        }
    }
}

#[derive(Default)]
pub(crate) struct Report {
    pub groups: BTreeMap<Uuid, Group>,
    pub unassigned: Performance,
}
impl Report {
    pub fn coverage(&self) -> serde_json::Value {
        let assigned = self.groups.values().map(|g| g.totals.closed).sum::<i64>();
        let pending = self
            .groups
            .values()
            .map(|g| g.adherence[&Adherence::Pending].closed)
            .sum::<i64>();
        let scored = self.groups.values().map(|g| g.overall_trades).sum::<i64>();
        serde_json::json!({"closed":assigned+self.unassigned.closed,"assigned":assigned,"unassigned":self.unassigned.closed,"pending":pending,"scored":scored,"allSkipped":assigned-pending-scored})
    }
}

#[derive(sqlx::FromRow)]
struct AppliedTrade {
    selected_edges: Json<Vec<SelectedEdge>>,
    rule_groups: Json<Vec<RuleGroup>>,
    playbook_id: Option<Uuid>,
    name: Option<String>,
    archived: bool,
    version: Option<i32>,
    net: Decimal,
    entry: Json<Vec<PlaybookRule>>,
    exit: Json<Vec<PlaybookRule>>,
    answers: Json<Answers>,
}
impl AppliedTrade {
    fn score(&self, edge: &ID, tactic: Option<&ID>) -> (RuleScore, RuleScore) {
        let groups = self
            .rule_groups
            .iter()
            .filter(|g| {
                g.edge_id.is_none()
                    || (g.edge_id.as_ref() == Some(edge)
                        && (tactic.is_none()
                            || g.tactic_id.is_none()
                            || g.tactic_id.as_ref() == tactic))
            })
            .collect::<Vec<_>>();
        let score = |rules: &[PlaybookRule], entry: bool| {
            let ids = groups
                .iter()
                .flat_map(|g| {
                    if entry {
                        &g.entry_rule_ids
                    } else {
                        &g.exit_rule_ids
                    }
                })
                .map(|id| id.0.as_str())
                .collect::<HashSet<_>>();
            RuleScore::score(
                &rules
                    .iter()
                    .filter(|r| ids.contains(r.id.0.as_str()))
                    .cloned()
                    .collect::<Vec<_>>(),
                &self.answers,
            )
        };
        (score(&self.entry, true), score(&self.exit, false))
    }
}
fn include(total: &mut RuleScore, trades: &mut i64, score: RuleScore) {
    if score.ratio.is_some() {
        *total = total.combine(score);
        *trades += 1;
    }
}

pub async fn playbook_stats(
    pool: &PgPool,
    user: Uuid,
    workspace: Uuid,
) -> anyhow::Result<Vec<PlaybookStats>> {
    let report = playbook_report(pool, user, Some(workspace), None, None).await?;
    Ok(report
        .groups
        .into_values()
        .map(|g| {
            let totals = g.totals;
            PlaybookStats {
                edges: g.edges.into_values().map(SetupStats::from).collect(),
                playbook_id: ID(g.playbook_id.to_string()),
                closed: totals.closed,
                net: totals.net,
                wins: totals.wins,
                losses: totals.losses,
                breakeven: totals.breakeven,
                win_rate: totals.win_rate,
                entry: g.entry,
                exit: g.exit,
                overall: g.overall,
                entry_trades: g.entry_trades,
                exit_trades: g.exit_trades,
                overall_trades: g.overall_trades,
            }
        })
        .collect())
}

pub(crate) async fn playbook_report(
    pool: &PgPool,
    user: Uuid,
    workspace: Option<Uuid>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> anyhow::Result<Report> {
    let band = crate::users::settings::get(pool, user)
        .await?
        .breakeven_band;
    let names = sqlx::query_as::<_, (Uuid, Uuid, bool, String, bool)>(
        "SELECT e.playbook_id,e.id,false,l.name,e.archived_at IS NOT NULL OR l.archived_at IS NOT NULL
         FROM playbook_edges e JOIN journal_labels l ON l.id=e.label_id WHERE e.user_id=$1
         UNION ALL SELECT t.playbook_id,t.id,true,l.name,t.archived_at IS NOT NULL OR l.archived_at IS NOT NULL OR e.archived_at IS NOT NULL
         FROM playbook_tactics t JOIN journal_labels l ON l.id=t.label_id JOIN playbook_edges e ON e.id=t.edge_id WHERE t.user_id=$1"
    ).bind(user).fetch_all(pool).await?.into_iter().map(|(book,id,tactic,name,archived)| ((book,id,tactic),(name,archived))).collect::<BTreeMap<_,_>>();
    let rows = sqlx::query_as::<_, AppliedTrade>(sqlx::AssertSqlSafe(format!(
        "SELECT a.playbook_id,COALESCE(a.playbook_snapshot->'selected_edges','[]') AS selected_edges,
            COALESCE(a.playbook_snapshot->'rule_groups','[]') AS rule_groups,
            t.net,p.name,p.archived_at IS NOT NULL AS archived,(a.playbook_snapshot->>'version')::int AS version,
            COALESCE(a.playbook_snapshot->'entry_rules','[]') AS entry,
            COALESCE(a.playbook_snapshot->'exit_rules','[]') AS exit,COALESCE(a.playbook_answers,'{{}}') AS answers
         FROM trades t LEFT JOIN trade_annotations a ON a.user_id=t.user_id AND a.trade_id=t.id AND a.orphaned_at IS NULL
         LEFT JOIN playbooks p ON p.id=a.playbook_id AND p.user_id=t.user_id
         WHERE t.user_id=$1 AND ($2::uuid IS NULL OR t.workspace_id=$2) AND {ELIGIBLE}
           AND ($3::timestamptz IS NULL OR t.closed_at >= $3) AND ($4::timestamptz IS NULL OR t.closed_at < $4)"
    ))).bind(user).bind(workspace).bind(from).bind(to).fetch_all(pool).await?;
    let mut report = Report::default();
    let mut rules = BTreeMap::new();
    for row in rows {
        let Some(id) = row.playbook_id else {
            report.unassigned.record(row.net, band);
            continue;
        };
        let group = report.groups.entry(id).or_insert_with(|| Group {
            playbook_id: id,
            name: row.name.clone().unwrap_or_default(),
            archived: row.archived,
            ..Default::default()
        });
        let entry = RuleScore::score(&row.entry, &row.answers);
        let exit = RuleScore::score(&row.exit, &row.answers);
        group.record(row.net, band, entry, exit);
        if row.selected_edges.is_empty() {
            group
                .edges
                .entry("none".into())
                .or_insert_with(|| Group {
                    playbook_id: id,
                    name: "Shared rules only".into(),
                    ..Default::default()
                })
                .record(row.net, band, entry, exit);
        }
        for edge in row.selected_edges.iter() {
            let edge_id = Uuid::parse_str(&edge.id.0)?;
            let (name, archived) = names
                .get(&(id, edge_id, false))
                .cloned()
                .unwrap_or((edge.name.clone(), true));
            let edge_group = group
                .edges
                .entry(edge.id.0.clone())
                .or_insert_with(|| Group {
                    playbook_id: id,
                    edge_id: Some(edge_id),
                    name,
                    archived,
                    ..Default::default()
                });
            let (entry, exit) = row.score(&edge.id, None);
            edge_group.record(row.net, band, entry, exit);
            for tactic in &edge.tactics {
                let tactic_id = Uuid::parse_str(&tactic.id.0)?;
                let (name, archived) = names
                    .get(&(id, tactic_id, true))
                    .cloned()
                    .unwrap_or((tactic.name.clone(), true));
                let (entry, exit) = row.score(&edge.id, Some(&tactic.id));
                edge_group
                    .tactics
                    .entry(tactic.id.0.clone())
                    .or_insert_with(|| Group {
                        playbook_id: id,
                        edge_id: Some(edge_id),
                        tactic_id: Some(tactic_id),
                        name,
                        archived,
                        ..Default::default()
                    })
                    .record(row.net, band, entry, exit);
            }
        }
        let version = row.version.unwrap_or_default();
        for (section, list) in [("entry", &row.entry), ("exit", &row.exit)] {
            for rule in list.iter() {
                let origin = row.rule_groups.iter().find(|g| {
                    (if section == "entry" {
                        &g.entry_rule_ids
                    } else {
                        &g.exit_rule_ids
                    })
                    .contains(&rule.id)
                });
                let edge_id = origin
                    .and_then(|g| g.edge_id.as_ref())
                    .map(|id| id.0.clone());
                let tactic_id = origin
                    .and_then(|g| g.tactic_id.as_ref())
                    .map(|id| id.0.clone());
                let item = rules
                    .entry((
                        id,
                        version,
                        section,
                        edge_id.clone(),
                        tactic_id.clone(),
                        rule.id.0.clone(),
                    ))
                    .or_insert_with(|| RuleHistory {
                        origin: if tactic_id.is_some() {
                            "tactic"
                        } else if edge_id.is_some() {
                            "edge"
                        } else {
                            "playbook"
                        },
                        edge_id,
                        tactic_id,
                        version,
                        section,
                        rule_id: rule.id.0.clone(),
                        text: rule.text.clone(),
                        score: RuleScore::default(),
                        applicable: 0,
                    });
                item.score = item
                    .score
                    .combine(RuleScore::score(std::slice::from_ref(rule), &row.answers));
                item.applicable = item.score.followed + item.score.broken;
            }
        }
    }
    for ((key, ..), rule) in rules {
        report.groups.get_mut(&key).unwrap().rules.push(rule);
    }
    report.unassigned.finish();
    for group in report.groups.values_mut() {
        group.finish();
    }
    Ok(report)
}
