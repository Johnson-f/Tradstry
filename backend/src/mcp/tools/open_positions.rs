//! Position marks are read from stored holdings only.
use super::{
    TradstryMcp,
    common::{internal, page, plural, respond, signed_money, tool_error, trade_brief},
};
use crate::{mcp::McpCaller, trades::read};
use rmcp::{ErrorData, model::CallToolResult};
use rust_decimal::Decimal;
use serde_json::json;
impl TradstryMcp {
    pub(super) async fn open_positions(
        &self,
        caller: &McpCaller,
        workspace: Option<String>,
        limit: Option<u32>,
        cursor: Option<String>,
    ) -> Result<CallToolResult, ErrorData> {
        let workspaces = match self
            .workspace_list(caller.user_id, workspace.as_deref())
            .await?
        {
            Ok(workspaces) => workspaces,
            Err(message) => return Ok(tool_error(message)),
        };
        let mut positions = Vec::new();
        let mut unrealized_total = Decimal::ZERO;
        let mut priced = 0;
        for workspace in &workspaces {
            let rows = read::open_trades(&self.pool, caller.user_id, workspace.id)
                .await
                .map_err(internal)?;
            let marks = read::unrealized(&self.pool, caller.user_id, workspace.id)
                .await
                .map_err(internal)?;
            for row in rows {
                let mark = marks.get(&row.id);
                if let Some((_, unrealized)) = mark {
                    unrealized_total += *unrealized;
                    priced += 1;
                }
                let mut position = trade_brief(&row);
                position["workspace"] = json!(workspace.name);
                position["openQuantity"] = json!(row.open_quantity);
                position["lastPrice"] = json!(mark.map(|m| m.0));
                position["unrealized"] = json!(mark.map(|m| m.1.round_dp(2)));
                position["realizedSoFar"] = json!(row.net);
                positions.push(position);
            }
        }
        let summary = if positions.is_empty() {
            "No open positions.".to_owned()
        } else if priced == 0 {
            format!(
                "{} open; no current prices to value them.",
                plural(positions.len(), "position", "positions")
            )
        } else {
            format!(
                "{} open, unrealised P&L {} across the {priced} with a current price.",
                plural(positions.len(), "position", "positions"),
                signed_money(unrealized_total)
            )
        };
        positions.sort_by_key(|v| {
            (
                std::cmp::Reverse(v["openedAt"].as_str().unwrap_or_default().to_owned()),
                v["id"].to_string(),
            )
        });
        let (range, mut data) = match page(
            caller.user_id,
            json!(["positions", workspaces]),
            cursor.as_deref(),
            limit,
            positions.len(),
        ) {
            Ok(v) => v,
            Err(e) => return Ok(tool_error(e)),
        };
        data["positions"] = json!(&positions[range]);
        data["priced"] = json!(priced);
        data["unrealizedTotal"] = json!((priced > 0).then(|| unrealized_total.round_dp(2)));
        Ok(respond(summary, data))
    }
}
