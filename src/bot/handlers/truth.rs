use async_trait::async_trait;

use crate::agents::feedback::RoastGuidance;
use crate::bot::context;
use crate::bot::handler::{HandlerContext, HandlerReply, MessageHandler};
use crate::error::BotError;

/// Handler for "is this true?" / "is that true?" truth checks.
pub struct TruthHandler;

fn contains_truth_question(content: &str) -> bool {
    let lower = content.to_lowercase();
    lower.contains("is this true?")
        || lower.contains("is this true ?")
        || lower.contains("is that true?")
        || lower.contains("is that true ?")
}

#[async_trait]
impl MessageHandler for TruthHandler {
    fn name(&self) -> &'static str {
        "truth"
    }

    fn priority(&self) -> u8 {
        3
    }

    async fn can_handle(&self, ctx: &HandlerContext<'_>) -> bool {
        contains_truth_question(&ctx.message.content)
    }

    async fn handle(&self, ctx: &HandlerContext<'_>) -> Result<Option<HandlerReply>, BotError> {
        let msg = ctx.message;
        tracing::info!(
            "Truth check triggered by {} in channel {}",
            msg.author.name,
            msg.channel_id
        );

        let channel_ctx =
            context::fetch_channel_context(ctx.serenity_ctx, msg.channel_id, msg).await?;
        let guidance = RoastGuidance::load(ctx.memory.as_ref()).await;

        let output = crate::agents::roast_truth(&ctx.llm_service, &channel_ctx, &guidance).await?;

        ctx.memory
            .record_roast(&msg.author.id.to_string(), None, "truth")
            .await?;

        let meta =
            super::build_feedback_meta("truth", &ctx.llm_service, &channel_ctx, &guidance, &output);
        Ok(Some(HandlerReply::tracked(output.response, meta)))
    }
}
