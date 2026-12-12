use std::sync::Arc;

use async_graphql::{Context, Result};
use sqlx::PgPool;
use tokio::sync::OnceCell;

use super::errors::to_graphql;
use crate::{
    auth::{AuthClaims, TokenKind, stytch::StytchApi},
    users::{self, Provisioning, User},
};

/// The caller's Tradstry user, loaded once per GraphQL request however many
/// resolvers ask for it.
#[derive(Default)]
pub struct RequestUser(OnceCell<User>);

pub async fn current_user(ctx: &Context<'_>) -> Result<User> {
    let claims = ctx.data::<AuthClaims>()?;
    if claims.kind == TokenKind::ConnectedApp
        && !claims.scopes().any(|scope| scope == crate::mcp::READ_SCOPE)
    {
        return Err(super::errors::coded(
            "Reading your journal requires tradstry:read permission",
            "INSUFFICIENT_SCOPE",
        ));
    }
    current_identity(ctx).await
}

pub(super) async fn current_identity(ctx: &Context<'_>) -> Result<User> {
    let load = || async {
        let claims = ctx.data::<AuthClaims>()?;
        let pool = ctx.data::<PgPool>()?;
        match claims.kind {
            TokenKind::Session => {
                users::provision_user(
                    pool,
                    ctx.data::<Arc<dyn StytchApi>>()?.as_ref(),
                    &claims.sub,
                    claims.full_name(),
                    claims.email(),
                )
                .await
            }
            TokenKind::ConnectedApp => {
                users::load_user(
                    pool,
                    &claims.sub,
                    claims.full_name(),
                    claims.email(),
                    Provisioning::ExistingOnly,
                )
                .await
            }
        }
        .map_err(to_graphql)
    };
    match ctx.data_opt::<RequestUser>() {
        Some(cached) => cached.0.get_or_try_init(load).await.cloned(),
        None => load().await,
    }
}
