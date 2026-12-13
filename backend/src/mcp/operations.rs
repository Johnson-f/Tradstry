//! One database transaction per user instruction. A preview runs the same domain
//! validation and rolls back its savepoint before storing just the challenge.
use super::{McpCaller, tools::common::reply};
use crate::trades::service::TradeError;
use chrono::{Duration, Utc};
use futures_util::future::BoxFuture;
use rmcp::model::CallToolResult;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(
    deny_unknown_fields,
    bound(deserialize = "T: serde::de::DeserializeOwned")
)]
pub struct Request<T> {
    /// Fresh operationId from an earlier read. Keep it for retries.
    pub operation_id: String,
    pub confirmation_token: Option<String>,
    #[serde(deserialize_with = "command")]
    pub command: T,
}

fn command<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(
    d: D,
) -> std::result::Result<T, D::Error> {
    use serde::{Deserialize, de::Error};
    fn contains_null(v: &Value) -> bool {
        match v {
            Value::Null => true,
            Value::Object(m) => m.values().any(contains_null),
            Value::Array(a) => a.iter().any(contains_null),
            _ => false,
        }
    }
    let v = Value::deserialize(d)?;
    if contains_null(&v) {
        return Err(D::Error::custom(
            "Omit unchanged fields. Null is not a clear action.",
        ));
    }
    serde_json::from_value(v).map_err(D::Error::custom)
}

pub(super) type Tx<'a> = Transaction<'a, Postgres>;
pub(super) type Result<T> = std::result::Result<T, TradeError>;

pub(super) fn hash(value: &Value) -> String {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.to_string().as_bytes()))
}

pub(super) fn id(text: &str) -> Result<Uuid> {
    text.parse().map_err(|_| {
        TradeError::Invalid("invalid_id", "Use the exact ID from a read result.".into())
    })
}
pub(super) fn invalid<T>(message: impl Into<String>) -> Result<T> {
    Err(TradeError::Invalid("invalid_request", message.into()))
}

pub(super) struct Change {
    pub receipt: Value,
    pub data: Value,
    pub preview: Option<Value>,
    pub unchanged: bool,
}

impl Change {
    pub fn saved(receipt: Value, data: Value) -> Self {
        Self {
            receipt,
            data,
            preview: None,
            unchanged: false,
        }
    }
    pub fn unchanged(receipt: Value) -> Self {
        Self {
            data: receipt.clone(),
            receipt,
            unchanged: true,
            preview: None,
        }
    }
}

#[derive(sqlx::FromRow)]
struct Operation {
    command_hash: String,
    receipt: Option<Value>,
    preview_hash: Option<String>,
    token_hash: Option<String>,
    valid: Option<bool>,
}

pub(super) fn failure(error: TradeError) -> CallToolResult {
    let (code, message) = match error {
        TradeError::Invalid(code, msg) => (code, msg),
        TradeError::NotFound => (
            "not_found",
            "That record is unavailable. Refresh the list.".into(),
        ),
        TradeError::Conflict => (
            "conflict",
            "The record changed. Read it again and ask before replacing anything.".into(),
        ),
        TradeError::LabelExists(_) => (
            "label_exists",
            "That label already exists. Choose it from get_playbooks.".into(),
        ),
        TradeError::Internal(_) => (
            "unavailable",
            "Could not finish the request. Retry with the same operation_id.".into(),
        ),
        TradeError::Rejected(_, _) => ("rejected", "This change cannot be applied.".into()),
    };
    if code == "VARIATION_REQUIRED" {
        return reply(
            "needs_input",
            &message,
            json!({"missing":["variation_id"],"nextActions":[message]}),
        );
    }
    if let Some(field) = code.strip_prefix("missing_") {
        return reply(
            "needs_input",
            &message,
            json!({"missing":[field],"nextActions":[message]}),
        );
    }
    reply("error", &message, json!({"code":code,"message":message}))
}

pub(super) async fn execute<F>(
    pool: &PgPool,
    caller: &McpCaller,
    tool: &str,
    operation_id: &str,
    token: Option<&str>,
    command: Value,
    run: F,
) -> CallToolResult
where
    F: for<'a> FnOnce(&'a mut Tx<'static>) -> BoxFuture<'a, Result<Change>>,
{
    try_execute(pool, caller, tool, operation_id, token, command, run)
        .await
        .unwrap_or_else(failure)
}

async fn try_execute<F>(
    pool: &PgPool,
    caller: &McpCaller,
    tool: &str,
    operation_id: &str,
    token: Option<&str>,
    command: Value,
    run: F,
) -> Result<CallToolResult>
where
    F: for<'a> FnOnce(&'a mut Tx<'static>) -> BoxFuture<'a, Result<Change>>,
{
    if !caller.can_write {
        return invalid("Write permission required.");
    }
    let op = id(operation_id)?;
    let timestamp = op
        .get_timestamp()
        .filter(|_| op.get_version_num() == 7)
        .ok_or_else(|| {
            TradeError::Invalid(
                "invalid_operation",
                "Use a fresh operationId from a read.".into(),
            )
        })?;
    let issued = timestamp.to_unix().0 as i64;
    let age = Utc::now().timestamp() - issued;
    if !(-60..Duration::days(30).num_seconds()).contains(&age) {
        return invalid(
            "Expired operation ID. Reconcile the current record before starting a new operation.",
        );
    }
    let user = caller.user_id;
    let client = &caller.client_id;
    let digest = hash(&json!([tool, command]));
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("mcp:{user}:{client}:{op}"))
        .execute(&mut *tx)
        .await?;
    let prior=sqlx::query_as::<_,Operation>("SELECT command_hash, receipt, preview_hash, token_hash, confirm_until > clock_timestamp() AS valid
            FROM mcp_operations WHERE user_id=$1 AND client_id=$2 AND operation_id=$3 FOR UPDATE")
            .bind(user).bind(client).bind(op).fetch_optional(&mut *tx).await?;
    if let Some(old) = &prior {
        if old.valid == Some(false) {
            return invalid("Expired preview. Read the record again and start a new operation.");
        }
        if old.command_hash != digest {
            return invalid("This operation ID belongs to a different instruction.");
        }
        if let Some(receipt) = &old.receipt {
            return Ok(reply(
                "replayed",
                "Already completed. Read the record for its current contents.",
                receipt.clone(),
            ));
        }
    }
    if let Some(token) = token
        && !prior.as_ref().is_some_and(|old| {
            old.valid == Some(true) && old.token_hash.as_ref() == Some(&hash(&json!(token)))
        })
    {
        return invalid("Invalid or expired confirmation. Get a new preview.");
    }
    sqlx::query("DELETE FROM mcp_operations WHERE ctid IN (SELECT ctid FROM mcp_operations WHERE expires_at < now() ORDER BY expires_at LIMIT 50 FOR UPDATE SKIP LOCKED)")
            .execute(&mut *tx).await?;
    sqlx::query("SAVEPOINT domain_write")
        .execute(&mut *tx)
        .await?;
    let change = run(&mut tx).await;
    let preview_hash = change
        .as_ref()
        .ok()
        .and_then(|c| c.preview.as_ref())
        .map(hash);
    if let Some(old) = &prior
        && old.preview_hash != preview_hash
    {
        // A failed recheck consumes the challenge, even if the old state later returns.
        sqlx::query("ROLLBACK TO SAVEPOINT domain_write")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE mcp_operations SET confirm_until=clock_timestamp() WHERE user_id=$1 AND client_id=$2 AND operation_id=$3")
                .bind(user).bind(client).bind(op).execute(&mut *tx).await?;
        tx.commit().await?;
        return Err(TradeError::Conflict);
    }
    let mut change = change?;
    let mut challenge = None;
    let mut receipt = None;
    let response = if let Some(preview) = change.preview
        && token.is_none()
    {
        sqlx::query("ROLLBACK TO SAVEPOINT domain_write")
            .execute(&mut *tx)
            .await?;
        let secret: String =
            sqlx::query_scalar("SELECT gen_random_uuid()::text || gen_random_uuid()::text")
                .fetch_one(&mut *tx)
                .await?;
        challenge = Some(hash(&json!(secret)));
        reply(
            "confirmation_required",
            "Show these changes and wait for explicit confirmation.",
            json!({
                "operationId":op,"preview":preview,"confirmationToken":secret,"expiresInSeconds":600,
                "nextActions":["Only after approval, repeat the identical command with confirmation_token."]}),
        )
    } else {
        if token.is_some() {
            let valid:bool=sqlx::query_scalar("SELECT confirm_until > clock_timestamp() FROM mcp_operations WHERE user_id=$1 AND client_id=$2 AND operation_id=$3")
                    .bind(user).bind(client).bind(op).fetch_one(&mut *tx).await?;
            if !valid {
                return invalid("Confirmation expired. Get a new preview.");
            }
        }
        let status = if change.unchanged {
            "unchanged"
        } else {
            "saved"
        };
        change.receipt["operationId"] = json!(op);
        change.receipt["outcome"] = json!(status);
        change.data["receipt"] = change.receipt.clone();
        receipt = Some(change.receipt);
        reply(
            status,
            if change.unchanged {
                "Already up to date."
            } else {
                "Saved in Tradstry."
            },
            change.data,
        )
    };
    sqlx::query("INSERT INTO mcp_operations(user_id,client_id,operation_id,command_hash,receipt,preview_hash,token_hash,confirm_until)
              VALUES($1,$2,$3,$4,$5,$6,$7,CASE WHEN $7::text IS NOT NULL THEN clock_timestamp()+interval '10 minutes' END)
              ON CONFLICT(user_id,client_id,operation_id) DO UPDATE SET receipt=excluded.receipt,
              preview_hash=excluded.preview_hash,token_hash=excluded.token_hash,confirm_until=excluded.confirm_until")
          .bind(user).bind(client).bind(op).bind(digest).bind(receipt)
          .bind(if challenge.is_some(){preview_hash}else{None})
          .bind(challenge).execute(&mut *tx).await?;
    if tx.commit().await.is_err() {
        return Ok(reply(
            "unknown",
            "Save not confirmed. Retry only with this same operation_id.",
            json!({"operationId":op}),
        ));
    }
    Ok(response)
}
