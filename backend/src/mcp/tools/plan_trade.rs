use axum::http::request::Parts;
use rmcp::{
    ErrorData,
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    TradstryMcp,
    common::{ask, caller, internal, page, reads, respond, tool_error},
    plan_args::{PlanArgs, sizing_json, trade_error},
};
use crate::{
    mcp::operations::hash,
    trades::plans::{self, PlanRow},
};

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Status {
    #[default]
    Open,
    Linked,
    Skipped,
    All,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(extend("type" = "object"))]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Query {
    Size {
        plan: PlanArgs,
    },
    Detail {
        plan_id: String,
    },
    List {
        workspace: Option<String>,
        #[serde(default)]
        status: Status,
        limit: Option<u32>,
        cursor: Option<String>,
    },
}

pub(super) fn plan_json(p: &PlanRow, detail: bool) -> Value {
    let mut data = json!({"id":p.id,"workspaceId":p.workspace_id,"assetClass":p.asset_class,"symbol":p.symbol,"side":p.direction,"status":p.status,
        "averageEntry":p.entry,"stop":p.stop,"target":p.target,"risk":p.risk,"quantity":p.quantity,"tradeId":p.trade_id,
        "roundUp":p.round_up,"createdAt":p.created_at,"updatedAt":p.updated_at,
        "entries":p.tranches.iter().map(|t|json!({"price":t.entry,"percent":t.percent})).collect::<Vec<_>>()});
    data["revision"] = json!(hash(&json!([data, p.note])));
    if detail {
        data["note"] = json!(p.note);
    }
    data
}

#[tool_router(router=plan_trade_router,vis="pub(super)")]
impl TradstryMcp {
    /// Size a stock or option position using one entry or weighted entries and the selected workspace risk rule. Or list saved position plans and read detail. Never saves or submits an order.
    #[tool(name="plan_trade",meta=reads(),annotations(title="Calculate or read position plans",read_only_hint=true,destructive_hint=false,open_world_hint=false))]
    async fn plan_trade(
        &self,
        Parameters(args): Parameters<Query>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let user = caller(&parts)?.user_id;
        match args {
            Query::Size { plan } => {
                let workspace = match self.one_workspace(user, plan.workspace.as_deref()).await? {
                    Ok(w) => w,
                    Err(msg) => {
                        return Ok(ask("workspace", msg, json!(self.workspaces(user).await?)));
                    }
                };
                let mut conn = self.pool.acquire().await.map_err(internal)?;
                let prepared =
                    match Self::prepare_plan(&mut conn, user, &workspace, &plan, String::new())
                        .await?
                    {
                        Ok(v) => v,
                        Err(msg) => return Ok(ask("plan", msg, json!([]))),
                    };
                let sizing = match plans::size(&prepared.input) {
                    Ok(v) => v,
                    Err(e) => return Ok(tool_error(trade_error(e)?)),
                };
                let (summary, value) = sizing_json(&prepared, &sizing);
                Ok(respond(summary, value))
            }
            Query::Detail { plan_id } => {
                let Ok(key) = plan_id.parse::<Uuid>() else {
                    return Ok(tool_error("Use a valid plan ID."));
                };
                let row = sqlx::query_as::<_, PlanRow>(sqlx::AssertSqlSafe(format!(
                    "SELECT {} FROM trade_plans WHERE user_id=$1 AND id=$2",
                    plans::COLUMNS
                )))
                .bind(user)
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .map_err(internal)?;
                Ok(match row {
                    Some(p) => respond(format!("{} position plan.", p.symbol), plan_json(&p, true)),
                    None => tool_error("Plan unavailable."),
                })
            }
            Query::List {
                workspace,
                status,
                limit,
                cursor,
            } => {
                let workspaces = match self.workspace_list(user, workspace.as_deref()).await? {
                    Ok(v) => v,
                    Err(msg) => {
                        return Ok(ask("workspace", msg, json!(self.workspaces(user).await?)));
                    }
                };
                let owners = workspaces.iter().map(|w| w.id).collect::<Vec<_>>();
                let state = match status {
                    Status::All => None,
                    Status::Open => Some("open"),
                    Status::Skipped => Some("skipped"),
                    Status::Linked => Some("linked"),
                };
                let criteria = "FROM trade_plans WHERE user_id=$1 AND workspace_id=ANY($2) AND ($3::text IS NULL OR status=$3)";
                let count: i64 =
                    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {criteria}")))
                        .bind(user)
                        .bind(&owners)
                        .bind(state)
                        .fetch_one(&self.pool)
                        .await
                        .map_err(internal)?;
                let (range, mut data) = match page(
                    user,
                    json!(["plans", owners, status]),
                    cursor.as_deref(),
                    limit,
                    count as usize,
                ) {
                    Ok(v) => v,
                    Err(e) => return Ok(tool_error(e)),
                };
                let rows = sqlx::query_as::<_, PlanRow>(sqlx::AssertSqlSafe(format!(
                    "SELECT {} {criteria} ORDER BY created_at DESC,id LIMIT $4 OFFSET $5",
                    plans::COLUMNS
                )))
                .bind(user)
                .bind(&owners)
                .bind(state)
                .bind(range.len() as i64)
                .bind(range.start as i64)
                .fetch_all(&self.pool)
                .await
                .map_err(internal)?;
                data["plans"] = json!(
                    rows.iter()
                        .map(|p| {
                            let mut value = plan_json(p, false);
                            value["workspace"] = json!(
                                workspaces
                                    .iter()
                                    .find(|w| w.id == p.workspace_id)
                                    .map(|w| &w.name)
                            );
                            value["operationId"] = json!(crate::db::new_id());
                            value
                        })
                        .collect::<Vec<_>>()
                );
                Ok(respond(format!("{count} matching plans."), data))
            }
        }
    }
}
