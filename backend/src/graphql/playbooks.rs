use super::{
    brokerage::require_web_session, trades::trade_error, user::current_user, workspaces::parse_id,
};
use crate::trades::playbooks::{self, Playbook, PlaybookInput, PlaybookRef, Write};
use async_graphql::{Context, ID, Object, Result};
use sqlx::PgPool;

#[derive(Default)]
pub struct PlaybookQuery;

#[Object]
impl PlaybookQuery {
    async fn playbook_assignment_preview(
        &self,
        ctx: &Context<'_>,
        workspace_id: ID,
        trade_id: ID,
        expected_version: Option<i32>,
        change: playbooks::PlaybookChange,
    ) -> Result<playbooks::AssignmentPreview> {
        let (pool, user, workspace) = super::trades::context(ctx, &workspace_id).await?;
        playbooks::preview(&pool, user, workspace, &trade_id, expected_version, &change)
            .await
            .map_err(trade_error)
    }
    async fn playbook_stats(
        &self,
        ctx: &Context<'_>,
        workspace_id: ID,
    ) -> Result<Vec<crate::analytics::PlaybookStats>> {
        let (pool, user, workspace) = super::trades::context(ctx, &workspace_id).await?;
        crate::analytics::playbook_stats(&pool, user, workspace)
            .await
            .map_err(super::errors::to_graphql)
    }
    async fn playbooks(
        &self,
        ctx: &Context<'_>,
        #[graphql(default)] include_archived: bool,
    ) -> Result<Vec<PlaybookRef>> {
        playbooks::list(
            ctx.data::<PgPool>()?,
            current_user(ctx).await?.id,
            include_archived,
        )
        .await
        .map_err(trade_error)
    }
    async fn playbook(&self, ctx: &Context<'_>, id: ID) -> Result<Playbook> {
        let user = current_user(ctx).await?;
        let mut conn = ctx
            .data::<PgPool>()?
            .acquire()
            .await
            .map_err(|e| trade_error(e.into()))?;
        playbooks::get(&mut conn, user.id, parse_id(&id)?)
            .await
            .map_err(trade_error)
    }
}

#[derive(Default)]
pub struct PlaybookMutation;

async fn write(ctx: &Context<'_>, id: ID, op: Write) -> Result<Playbook> {
    require_web_session(ctx)?;
    playbooks::write(
        ctx.data::<PgPool>()?,
        current_user(ctx).await?.id,
        parse_id(&id)?,
        op,
    )
    .await
    .map_err(trade_error)
}

#[Object]
impl PlaybookMutation {
    async fn create_playbook(
        &self,
        ctx: &Context<'_>,
        id: ID,
        input: PlaybookInput,
    ) -> Result<Playbook> {
        write(ctx, id, Write::Create(input)).await
    }
    async fn update_playbook(
        &self,
        ctx: &Context<'_>,
        id: ID,
        expected_version: i32,
        input: PlaybookInput,
    ) -> Result<Playbook> {
        write(ctx, id, Write::Edit(expected_version, input)).await
    }
    async fn set_playbook_archived(
        &self,
        ctx: &Context<'_>,
        id: ID,
        expected_version: i32,
        archived: bool,
    ) -> Result<Playbook> {
        write(ctx, id, Write::Archive(expected_version, archived)).await
    }
}
