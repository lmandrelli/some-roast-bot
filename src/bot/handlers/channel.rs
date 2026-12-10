use async_trait::async_trait;

use crate::agents::feedback::RoastGuidance;
use crate::bot::context;
use crate::bot::handler::{HandlerContext, HandlerReply, MessageHandler};
use crate::error::BotError;

/// Handler for channel roasts (bot tagged alone).
pub struct ChannelHandler;

#[async_trait]
impl MessageHandler for ChannelHandler {
    fn name(&self) -> &'static str {
        "channel"
    }

    fn priority(&self) -> u8 {
        12
    }

    async fn can_handle(&self, ctx: &HandlerContext<'_>) -> bool {
        if !ctx.mentions_me {
            return false;
        }

        if super::is_reply_to_social_link(ctx) {
            tracing::info!(
                "Handler '{}' ignored: reply to a transformed social link in channel {}",
                self.name(),
                ctx.message.channel_id
            );
            return false;
        }

        true
    }

    async fn handle(&self, ctx: &HandlerContext<'_>) -> Result<Option<HandlerReply>, BotError> {
        let msg = ctx.message;
        tracing::info!("Channel roast triggered by {}", msg.author.name);

        let triggerer_id = msg.author.id.to_string();
        let channel_ctx =
            context::fetch_channel_context(ctx.serenity_ctx, msg.channel_id, msg).await?;
        let guidance = RoastGuidance::load(ctx.memory.as_ref()).await;

        let output =
            crate::agents::roast_channel(&ctx.llm_service, &channel_ctx, &guidance).await?;

        ctx.memory
            .record_roast(&triggerer_id, None, "general")
            .await?;

        let meta = super::build_feedback_meta(
            "channel",
            &ctx.llm_service,
            &channel_ctx,
            &guidance,
            &output,
        );
        Ok(Some(HandlerReply::tracked(output.response, meta)))
    }
}
