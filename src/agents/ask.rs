use std::time::Instant;

use tracing::Instrument;

use crate::agents::intent::Intent;
use crate::agents::llm::{self, ASK_LIMITS, Limits, LlmService};
use crate::bot::context::{AuthorIdentity, ChannelContext};
use crate::error::LlmError;

/// Ask the AI a question with sarcastic roast flavor.
pub async fn ask(
    llm_service: &LlmService,
    asker: &AuthorIdentity,
    question: &str,
    context: &ChannelContext,
) -> Result<String, LlmError> {
    answer(
        llm_service,
        crate::agents::preambles::ASK,
        "/ask",
        asker,
        question,
        context,
        ASK_LIMITS,
    )
    .await
}

/// Answer a slash-command question with the recent channel messages (and
/// their images) as context.
pub(crate) async fn answer(
    llm_service: &LlmService,
    preamble: &str,
    command: &'static str,
    asker: &AuthorIdentity,
    question: &str,
    context: &ChannelContext,
    limits: Limits,
) -> Result<String, LlmError> {
    let mut intent = Intent::new(
        llm_service,
        preamble,
        Some(question),
        format!(
            "{} (<@{}>) asks with {command}: {question}",
            asker.name, asker.id
        ),
        None,
    );
    intent.preamble =
        crate::agents::preambles::with_date(&intent.preamble, chrono::Utc::now().date_naive());

    async move {
        let started = Instant::now();
        tracing::info!(
            author = %asker.name,
            channel = %format!("{}#{}", context.guild_name, context.channel_name),
            transcript = context.messages.len(),
            question = ?llm::excerpt(question, 200),
            "{command} request"
        );
        intent.log();
        let result = llm::with_timeout(limits.timeout, async {
            let step = Instant::now();
            let images = crate::agents::images::load_context_images(context).await;
            tracing::info!(
                ms = step.elapsed().as_millis() as u64,
                count = images.len(),
                "images loaded"
            );
            let (agent, _mcp_session) = llm_service.build_agent(&intent).await?;
            let message = crate::agents::prompt::prompt_message(intent.text(), context, &images);
            tracing::debug!(content = %llm::describe_message(&message, true), "user message");
            let run = llm::run_agent(&agent, message, limits).await?;
            let text = run.text.trim();
            if text.is_empty() {
                return Err(LlmError::EmptyResponse);
            }
            Ok(text.to_string())
        })
        .await;
        let ms = started.elapsed().as_millis() as u64;
        match &result {
            Ok(response) => tracing::info!(ms, chars = response.chars().count(), "{command} done"),
            Err(e) => tracing::error!(ms, error = %e, "{command} failed"),
        }
        result
    }
    .instrument(llm::request_span(command))
    .await
}
