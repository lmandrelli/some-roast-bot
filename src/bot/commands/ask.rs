use crate::agents::feedback::format_transcript_snapshot;
use crate::bot::{Context, Error, utils};
use crate::db::RoastRecord;

/// Ask the roast bot a question
#[poise::command(slash_command)]
pub async fn ask(
    ctx: Context<'_>,
    #[description = "Your question"] question: String,
) -> Result<(), Error> {
    ctx.defer().await?;

    let (asker, channel) = super::question_context(ctx).await;
    match crate::agents::ask(&ctx.data().llm_service, &asker, &question, &channel).await {
        Ok(response) => {
            if let Some(sent_msg) = super::send_answer(ctx, &response).await? {
                utils::add_feedback_reactions(ctx.serenity_context(), &sent_msg).await;
                let prompt_version = ctx
                    .data()
                    .memory
                    .get_active_prompt_lessons()
                    .await
                    .ok()
                    .flatten()
                    .map(|l| l.version)
                    .unwrap_or(0);
                let record = RoastRecord {
                    bot_message_id: sent_msg.id.to_string(),
                    channel_id: ctx.channel_id().to_string(),
                    trigger_message_id: ctx.id().to_string(),
                    triggerer_id: ctx.author().id.to_string(),
                    agent_type: "ask".into(),
                    register: None,
                    model_name: ctx.data().llm_service.model_name().to_string(),
                    prompt_version,
                    transcript: format_transcript_snapshot(&channel),
                    trigger_text: format!("/ask {question}"),
                    target_analysis: None,
                    response,
                };
                if let Err(e) = ctx.data().memory.record_roast_history(&record).await {
                    tracing::warn!(msg_id = %sent_msg.id, error = %e, "failed to record /ask history");
                }
            }
        }
        Err(e) => {
            tracing::error!("Ask command failed: {:?}", e);
            let error_response = crate::error::discord_error_response(&e);
            ctx.send(
                poise::CreateReply::default()
                    .content(error_response)
                    .ephemeral(true),
            )
            .await?;
        }
    }

    Ok(())
}
