use async_graphql::{ID, SimpleObject};
use rust_decimal::Decimal;
use sqlx::{PgPool, types::Json};
use std::collections::BTreeMap;
use uuid::Uuid;

use super::{Outcome, common::ratio, load::ELIGIBLE, outcome};
use crate::trades::{
    measure::money,
    playbooks::{Answers, PlaybookRule, RuleScore},
};

#[derive(SimpleObject, Default)]
pub struct PlaybookStats {
    variations: Vec<VariationStats>,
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

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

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
    pub fn metric(&self, m: Metric) -> Option<Decimal> {
        match m {
            Metric::WinRate => self.win_rate,
            Metric::Net => Some(self.net),
            Metric::AverageNet => self.average_net,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleHistory {
    variation_id: Option<Uuid>,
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
        serialize_with = "variation_values"
    )]
    pub variations: BTreeMap<String, Group>,
    pub variation_id: Option<Uuid>,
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
fn variation_values<S: serde::Serializer>(
    values: &BTreeMap<String, Group>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(values.values())
}

#[derive(SimpleObject)]
pub struct VariationStats {
    variation_id: Option<ID>,
    name: String,
    archived: bool,
    performance: Performance,
    entry: RuleScore,
    exit: RuleScore,
    overall: RuleScore,
    entry_trades: i64,
    exit_trades: i64,
    overall_trades: i64,
}
impl Group {
    pub fn view(&self, variation: Option<&str>) -> Option<&Self> {
        match variation {
            None => Some(self),
            Some(key) => self.variations.get(key),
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
        for k in [
            Adherence::AllFollowed,
            Adherence::WithBreak,
            Adherence::Pending,
            Adherence::AllSkipped,
        ] {
            self.adherence.entry(k).or_default().finish();
        }
        for child in self.variations.values_mut() {
            child.finish();
        }
    }
    pub fn selected(&self, filter: Option<Adherence>) -> &Performance {
        match filter {
            Some(a) => &self.adherence[&a],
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
    variation_id: Option<Uuid>,
    variation_name: Option<String>,
    variation_archived: bool,
    shared_entry: Json<Vec<String>>,
    shared_exit: Json<Vec<String>>,
    playbook_id: Option<Uuid>,
    name: Option<String>,
    archived: bool,
    version: Option<i32>,
    net: Decimal,
    entry: Json<Vec<PlaybookRule>>,
    exit: Json<Vec<PlaybookRule>>,
    answers: Json<Answers>,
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
            let t = g.totals;
            PlaybookStats {
                variations: g
                    .variations
                    .into_values()
                    .map(|v| VariationStats {
                        variation_id: v.variation_id.map(|id| ID(id.to_string())),
                        name: v.name,
                        archived: v.archived,
                        performance: v.totals,
                        entry: v.entry,
                        exit: v.exit,
                        overall: v.overall,
                        entry_trades: v.entry_trades,
                        exit_trades: v.exit_trades,
                        overall_trades: v.overall_trades,
                    })
                    .collect(),
                playbook_id: ID(g.playbook_id.to_string()),
                closed: t.closed,
                net: t.net,
                wins: t.wins,
                losses: t.losses,
                breakeven: t.breakeven,
                win_rate: t.win_rate,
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
    let rows=sqlx::query_as::<_,AppliedTrade>(sqlx::AssertSqlSafe(format!(
        "SELECT a.playbook_id, a.playbook_variation_id AS variation_id,
            COALESCE(v.name,a.playbook_snapshot#>>'{{variation,name}}') AS variation_name,
            v.archived_at IS NOT NULL AS variation_archived,
            COALESCE(a.playbook_snapshot->'shared_entry_rule_ids','[]') AS shared_entry,
            COALESCE(a.playbook_snapshot->'shared_exit_rule_ids','[]') AS shared_exit,
            t.net,p.name,p.archived_at IS NOT NULL AS archived,
            (a.playbook_snapshot->>'version')::int AS version,
            COALESCE(a.playbook_snapshot->'entry_rules','[]') AS entry,
            COALESCE(a.playbook_snapshot->'exit_rules','[]') AS exit, COALESCE(a.playbook_answers,'{{}}') AS answers
         FROM trades t LEFT JOIN trade_annotations a ON a.user_id=t.user_id AND a.trade_id=t.id AND a.orphaned_at IS NULL
         LEFT JOIN playbooks p ON p.id=a.playbook_id AND p.user_id=t.user_id
         LEFT JOIN playbook_variations v ON v.id=a.playbook_variation_id AND v.user_id=t.user_id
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
        let g = report.groups.entry(id).or_insert_with(|| Group {
            playbook_id: id,
            name: row.name.unwrap_or_default(),
            archived: row.archived,
            ..Default::default()
        });
        let entry = RuleScore::score(&row.entry, &row.answers);
        let exit = RuleScore::score(&row.exit, &row.answers);
        g.record(row.net, band, entry, exit);
        let key = row
            .variation_id
            .map_or_else(|| "none".into(), |id| id.to_string());
        g.variations
            .entry(key)
            .or_insert_with(|| Group {
                playbook_id: id,
                variation_id: row.variation_id,
                name: row.variation_name.unwrap_or_else(|| "No variation".into()),
                archived: row.variation_archived,
                ..Default::default()
            })
            .record(row.net, band, entry, exit);
        let version = row.version.unwrap_or_default();
        for (section, list) in [("entry", &row.entry), ("exit", &row.exit)] {
            for rule in list.iter() {
                let shared = if section == "entry" {
                    &row.shared_entry
                } else {
                    &row.shared_exit
                };
                let origin = if row.variation_id.is_none() || shared.contains(&rule.id.0) {
                    None
                } else {
                    row.variation_id
                };
                let item = rules
                    .entry((id, version, section, origin, rule.id.0.clone()))
                    .or_insert_with(|| RuleHistory {
                        variation_id: origin,
                        origin: if origin.is_some() {
                            "variation"
                        } else {
                            "shared"
                        },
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
    for g in report.groups.values_mut() {
        g.finish();
    }
    Ok(report)
}
