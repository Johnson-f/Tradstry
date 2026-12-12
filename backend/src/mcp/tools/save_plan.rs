use super::{
    TradstryMcp,
    common::{caller, writes},
};
use crate::{
    mcp::operations::{self, Change, Tx, id, invalid},
    trades::service::TradeError,
};
use axum::http::request::Parts;
use rmcp::{
    ErrorData,
    handler::server::{tool::Extension, wrapper::Parameters},
    model::CallToolResult,
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::{
    common::{Workspace, revision, trade_brief},
    journal_trade::{current, draft, persist},
    plan_args::{PlanArgs, sizing_json},
    plan_trade::plan_json,
};
use crate::trades::plans;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Create {
        plan: PlanArgs,
        #[serde(default)]
        note: String,
        calculation_fingerprint: Option<String>,
    },
    Link {
        plan_id: String,
        plan_revision: String,
        trade_id: String,
        trade_revision: String,
    },
}

async fn apply(tx: &mut Tx<'_>, user: Uuid, command: Command) -> operations::Result<Change> {
    match command {
        Command::Create {
            plan,
            note,
            calculation_fingerprint,
        } => {
            let choices = sqlx::query_as::<_, (Uuid, String)>(
                "SELECT id,name FROM workspaces WHERE user_id=$1 ORDER BY id FOR SHARE",
            )
            .bind(user)
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|(id, name)| Workspace { id, name })
            .collect::<Vec<_>>();
            let w = match plan.workspace.as_deref() {
                Some(s) => TradstryMcp::find(&choices, s.trim())
                    .map_err(|e| TradeError::Invalid("missing_workspace", e))?,
                None if choices.len() == 1 => choices[0].clone(),
                _ => {
                    return Err(TradeError::Invalid(
                        "missing_workspace",
                        "Choose a workspace with get_overview.".into(),
                    ));
                }
            };
            sqlx::query("SELECT user_id FROM user_settings WHERE user_id=$1 FOR SHARE")
                .bind(user)
                .execute(&mut **tx)
                .await?;
            let prepared = TradstryMcp::prepare_plan(tx, user, &w, &plan, note)
                .await
                .map_err(|_| TradeError::Internal(anyhow::anyhow!("Plan unavailable")))?
                .map_err(|e| TradeError::Invalid("missing_plan", e))?;
            let sizing = plans::size(&prepared.input)?;
            let (_, mut data) = sizing_json(&prepared, &sizing);
            let preview = calculation_fingerprint
                .filter(|old| data["calculationFingerprint"] != *old)
                .map(|old| json!({"previousFingerprint":old,"updatedCalculation":data}));
            let saved = plans::create_in(tx, user, w.id, &prepared.input).await?;
            let revision = plan_json(&saved, false)["revision"].clone();
            data["planId"] = json!(saved.id);
            data["revision"] = revision.clone();
            data["workspace"] = json!(w.name);
            let mut result = Change::saved(
                json!({"planId":saved.id,"revision":revision,"createdAt":saved.created_at,"balanceAsOf":prepared.as_of}),
                data,
            );
            result.preview = preview;
            Ok(result)
        }
        Command::Link {
            plan_id,
            plan_revision,
            trade_id,
            trade_revision,
        } => {
            let row = current(tx, user, &trade_id, &trade_revision).await?;
            let key = id(&plan_id)?;
            let plan = plans::locked(tx, user, key).await?;
            if plan_json(&plan, false)["revision"] != plan_revision {
                return Err(TradeError::Conflict);
            }
            if row.workspace_id != plan.workspace_id
                || row.direction.as_deref() != Some(plan.direction.as_str())
                || !(row.symbol.eq_ignore_ascii_case(&plan.symbol)
                    || row.underlying.eq_ignore_ascii_case(&plan.symbol))
                || row.asset_class != plan.asset_class
            {
                return invalid(
                    "Choose a trade with matching workspace, symbol, asset and direction.",
                );
            }
            let linked = plan.trade_id.as_ref() == Some(&row.id);
            if plan.trade_id.is_some() && !linked {
                return Err(TradeError::Conflict);
            }
            let risk_changed =
                row.initial_stop != Some(plan.stop) || row.planned_risk != Some(plan.risk);
            if linked && !risk_changed {
                return Ok(Change::unchanged(
                    json!({"planId":key,"tradeId":row.id,"revision":trade_revision}),
                ));
            }
            let preview=(row.initial_stop.is_some_and(|v|v!=plan.stop)||row.planned_risk.is_some_and(|v|v!=plan.risk)).then(||json!({
                "planId":key,"tradeId":row.id,"before":{"initialStop":row.initial_stop,"plannedRisk":row.planned_risk},
                "after":{"initialStop":plan.stop,"plannedRisk":plan.risk}}));
            let plan = if linked {
                plan
            } else {
                plans::link_in(tx, user, key, &trade_id).await?
            };
            let saved = if risk_changed {
                let mut input = draft(&row);
                input.initial_stop = Some(plan.stop);
                input.planned_risk = Some(plan.risk);
                persist(tx, user, &row, &input, None).await?.0
            } else {
                row
            };
            let mut result = Change::saved(
                json!({"planId":key,"tradeId":saved.id,"revision":revision(&saved),"planRevision":plan_json(&plan,false)["revision"]}),
                json!({"planId":key,"trade":trade_brief(&saved)}),
            );
            result.preview = preview;
            Ok(result)
        }
    }
}

#[tool_router(router = save_plan_router, vis = "pub(super)")]
impl TradstryMcp {
    /// Save a position plan on explicit instruction. Supply calculation_fingerprint when saving a preview. Link a saved plan to its trade and copy stop and risk together. Never submits orders.
    /// Use operation_id from a fresh read. Retry unchanged with the same ID. For confirmation_required, show the preview and wait for approval before supplying confirmation_token.
    #[tool(name = "save_plan", meta = writes(),annotations(title = "save plan",read_only_hint=false,destructive_hint=true,idempotent_hint=true,open_world_hint=false))]
    async fn save_plan(
        &self,
        Parameters(args): Parameters<operations::Request<Command>>,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let caller = caller(&parts)?;
        if let Some(refused) = self.require_write(caller) {
            return Ok(refused);
        }
        let user = caller.user_id;
        Ok(operations::execute(
            &self.pool,
            caller,
            "save_plan",
            &args.operation_id,
            args.confirmation_token.as_deref(),
            json!(&args.command),
            move |tx| Box::pin(apply(tx, user, args.command)),
        )
        .await)
    }
}
