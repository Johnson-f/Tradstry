use anyhow::Result;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    compute_with,
    model::{Outcome, StatTrade, Stats},
};
use crate::trades::{
    measure::money,
    read::{TRADE_COLUMNS, TradeRow},
};

pub(super) const ELIGIBLE: &str = "t.status = 'closed' AND t.parent_id IS NULL AND NOT t.non_economic AND t.net IS NOT NULL AND t.closed_at IS NOT NULL";

#[derive(async_graphql::SimpleObject, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradingVolume {
    pub bought: Decimal,
    pub sold: Decimal,
    pub total: Decimal,
    pub capital_deployed: Decimal,
}

/// Count execution portions, including those on open trades. A flip splits one order
/// between two trades, and strategy parents carry no fills of their own.
pub async fn trading_volume(
    pool: &PgPool,
    user_id: Uuid,
    workspace_id: Uuid,
) -> Result<TradingVolume> {
    volume_in(pool, user_id, Some(workspace_id), None, None).await
}

pub(crate) async fn volume_in(
    pool: &PgPool,
    user_id: Uuid,
    workspace_id: Option<Uuid>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> Result<TradingVolume> {
    let (bought, sold, entries): (Decimal, Decimal, Decimal) = sqlx::query_as(
        "WITH executions AS (
            SELECT f.quantity * f.price * (t.instrument->>'multiplier')::numeric AS dollars,
                   f.role IN ('open', 'add', 'flip_open') AS opening,
                   t.direction
            FROM trades t JOIN trade_fills f ON f.user_id = t.user_id AND f.trade_id = t.id
            WHERE t.user_id = $1 AND ($2::uuid IS NULL OR t.workspace_id = $2) AND t.kind = 'single'
              AND ($3::timestamptz IS NULL OR f.executed_at >= $3)
              AND ($4::timestamptz IS NULL OR f.executed_at < $4)
              AND f.role IN ('open', 'add', 'flip_open', 'reduce', 'close', 'flip_close', 'orphan')
              AND NOT f.derived AND f.fill_key NOT LIKE 'opening:%'
        )
        SELECT COALESCE(sum(dollars) FILTER (WHERE (direction = 'long') = opening), 0),
               COALESCE(sum(dollars) FILTER (WHERE (direction = 'short') = opening), 0),
               COALESCE(sum(dollars) FILTER (WHERE opening), 0)
        FROM executions",
    )
    .bind(user_id)
    .bind(workspace_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;
    Ok(TradingVolume {
        bought: money(bought),
        sold: money(sold),
        total: money(bought + sold),
        capital_deployed: money(entries),
    })
}

/// Statistics over closed, economic, top-level trades closed in the window,
/// in one workspace or all of the user's.
pub async fn stats(
    pool: &PgPool,
    user_id: Uuid,
    workspace_id: Option<Uuid>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> Result<Stats> {
    let rows = sqlx::query_as::<_, TradeRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {TRADE_COLUMNS} WHERE t.user_id = $1 AND ($2::uuid IS NULL OR t.workspace_id = $2)
           AND {ELIGIBLE}
           AND ($3::timestamptz IS NULL OR t.closed_at >= $3) AND ($4::timestamptz IS NULL OR t.closed_at < $4)"
    )))
    .bind(user_id)
    .bind(workspace_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    let breakeven_band = crate::users::settings::get(pool, user_id)
        .await?
        .breakeven_band;
    let skipped: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM trade_plans WHERE user_id = $1 AND ($2::uuid IS NULL OR workspace_id = $2)
           AND status = 'skipped' AND ($3::timestamptz IS NULL OR created_at >= $3)
           AND ($4::timestamptz IS NULL OR created_at < $4)",
    )
    .bind(user_id)
    .bind(workspace_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;
    let mut stats = compute_with(
        rows.iter()
            .filter_map(|row| {
                Some(StatTrade {
                    symbol: row.underlying.clone(),
                    direction: row.direction.clone(),
                    opened_at: row.opened_at,
                    closed_at: row.closed_at?,
                    net: row.net?,
                    return_pct: row.return_pct,
                    entry_cost: row.entry_cost,
                    holding_seconds: row.holding_seconds.unwrap_or_default(),
                    r: row.r_multiple(),
                    edges: row.edges.0.clone(),
                    entry_tactics: row.entry_tactics.0.clone(),
                    tags: row.tags.0.clone(),
                    mistakes: row.mistakes.0.clone(),
                    behavior: row.behavior,
                    planned: row.has_plan,
                    outcome: Outcome::default(),
                })
            })
            .collect(),
        breakeven_band,
    );
    stats.plans.skipped = usize::try_from(skipped).unwrap_or_default();
    Ok(stats)
}
