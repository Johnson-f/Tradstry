//! Read the applied copy, even after the reusable template changes.
use super::{
    TradstryMcp,
    common::{internal, page, respond, tool_error, trade_brief, trade_line},
    get_playbooks::{review_json, text_page},
    plan_trade::plan_json,
};
use crate::{
    mcp::{McpCaller, operations},
    trades::{notes, plans, playbooks, read},
};
use rmcp::{ErrorData, model::CallToolResult};
use serde_json::{Value, json};
use uuid::Uuid;

impl TradstryMcp {
    pub(super) async fn checklist(
        &self,
        user: Uuid,
        row: &read::TradeRow,
        offset: usize,
    ) -> Result<Value, crate::trades::service::TradeError> {
        if let (Some(key), Some(v), Some(_)) =
            (row.annotation_id, row.annotation_version, &row.playbook)
        {
            let review = playbooks::review(&mut *self.pool.acquire().await?, user, key, v).await?;
            return Ok(review_json(&review, offset));
        }
        Ok(Value::Null)
    }

    pub(super) async fn choices(&self, user: Uuid) -> Result<Value, ErrorData> {
        let books = playbooks::list(&self.pool, user, false)
            .await
            .map_err(internal)?;
        Ok(
            json!({"market":["trending","choppy","ranging","volatile"],"playbooks":&books[..books.len().min(20)],"truncated":books.len()>20,"more":"get_playbooks list"}),
        )
    }

    pub(super) async fn get_trade(
        &self,
        caller: &McpCaller,
        trade_id: String,
        offset: usize,
        cursor: Option<String>,
        include_choices: bool,
    ) -> Result<CallToolResult, ErrorData> {
        let rows = read::trades_by_id(&self.pool, caller.user_id, &[trade_id.trim().to_owned()])
            .await
            .map_err(internal)?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(tool_error(format!(
                "No trade with id \"{}\". Use get_trades search to look it up.",
                trade_id
            )));
        };
        let mut fills = read::fills(&self.pool, caller.user_id, &row.id)
            .await
            .map_err(internal)?;
        for leg in &row.children {
            fills.extend(
                read::fills(&self.pool, caller.user_id, leg)
                    .await
                    .map_err(internal)?,
            );
        }
        fills.sort_by_key(|f| f.executed_at);
        let (range, paging) = match page(
            caller.user_id,
            json!(["fills", row.id, super::common::revision(&row)]),
            cursor.as_deref(),
            Some(50),
            fills.len(),
        ) {
            Ok(p) => p,
            Err(e) => return Ok(tool_error(e)),
        };
        let workspace: Option<String> =
            sqlx::query_scalar("SELECT name FROM workspaces WHERE id = $1 AND user_id = $2")
                .bind(row.workspace_id)
                .bind(caller.user_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(internal)?;
        let plan = sqlx::query_as::<_, plans::PlanRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM trade_plans WHERE user_id=$1 AND trade_id=$2",
            plans::COLUMNS
        )))
        .bind(caller.user_id)
        .bind(&row.id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal)?;
        let note = row
            .notes
            .as_ref()
            .map(|note| notes::plain_text(&note.0))
            .unwrap_or_default();
        let behavior = row.behavior;

        let mut summary = trade_line(&row);
        if let Some(risk) = row.risk() {
            summary.push_str(&format!(", risking ${risk:.2}"));
        }
        summary.push('.');
        if note.is_empty() {
            summary.push_str(" No journal note yet.");
        }

        let mut value = trade_brief(&row);
        value["workspace"] = json!(workspace);
        value["fees"] = json!(row.fees);
        value["gross"] = json!(row.gross);
        value["initialStop"] = json!(row.initial_stop);
        value["plannedRisk"] = json!(row.planned_risk);
        value["risk"] = json!(row.risk());
        let (part, next) = text_page(&note, offset);
        value["note"] = json!(part);
        value["nextOffset"] = json!(next);
        value["fillPage"] = paging;
        value["review"] = match self.checklist(caller.user_id, &row, offset).await {
            Ok(v) => v,
            Err(e) => return Ok(operations::failure(e)),
        };
        if include_choices {
            value["choices"] = self.choices(caller.user_id).await?;
        }
        value["strategy"] = json!(row.strategy_label);
        value["legs"] = json!(row.children);
        value["behavior"] = json!({
            "conviction": behavior.conviction,
            "marketRegime": behavior.market_regime.map(|regime| regime.label()),
            "plannedPreMarket": behavior.planned_pre_market,
            "revengeTrade": behavior.revenge_trade,
            "brokeThirtyMinuteRule": behavior.broke_thirty_minute_rule,
            "ruleAdherence": behavior.rule_adherence,
        });
        value["fills"] = json!(
            fills[range]
                .iter()
                .map(|fill| json!({
                    "role": fill.role,
                    "executedAt": fill.executed_at,
                    "quantity": fill.quantity,
                    "price": fill.price,
                    "fee": fill.fee,
                }))
                .collect::<Vec<_>>()
        );
        value["plan"] = json!(plan.map(|p| plan_json(&p, true)));
        Ok(respond(summary, value))
    }
}
