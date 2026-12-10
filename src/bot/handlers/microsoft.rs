use async_trait::async_trait;

use crate::agents::feedback::RoastGuidance;
use crate::bot::context;
use crate::bot::handler::{HandlerContext, HandlerReply, MessageHandler};
use crate::error::BotError;

/// Handler for Microsoft/Windows keyword roasts.
pub struct MicrosoftHandler;

fn contains_microsoft_keywords(content: &str) -> bool {
    let lower = content.to_lowercase();
    lower.contains("microsoft") || lower.contains("windows")
}

#[async_trait]
impl MessageHandler for MicrosoftHandler {
    fn name(&self) -> &'static str {
        "microsoft"
    }

    fn priority(&self) -> u8 {
        2
    }

    async fn can_handle(&self, ctx: &HandlerContext<'_>) -> bool {
        contains_microsoft_keywords(&ctx.message.content)
    }

    async fn handle(&self, ctx: &HandlerContext<'_>) -> Result<Option<HandlerReply>, BotError> {
        let msg = ctx.message;
        tracing::info!(
            "Microsoft/Windows detected in message from {}",
            msg.author.name,
        );

        let channel_ctx =
            context::fetch_channel_context(ctx.serenity_ctx, msg.channel_id, msg).await?;
        let guidance = RoastGuidance::load(ctx.memory.as_ref()).await;

        let output = crate::agents::roast_microsoft(
            &ctx.llm_service,
            ctx.memory.as_ref(),
            &msg.author.name,
            &channel_ctx,
            &guidance,
        )
        .await?;

        ctx.memory
            .record_roast(&msg.author.id.to_string(), None, "microsoft")
            .await?;

        ctx.memory.increment_microsoft_count().await?;

        let meta = super::build_feedback_meta(
            "microsoft",
            &ctx.llm_service,
            &channel_ctx,
            &guidance,
            &output,
        );
        Ok(Some(HandlerReply::tracked(output.response, meta)))
    }
}
