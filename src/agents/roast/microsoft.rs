use crate::agents::feedback::RoastGuidance;
use crate::agents::intent::Intent;
use crate::agents::llm::LlmService;
use crate::agents::preambles::ROAST_MICROSOFT;
use crate::agents::roast::RoastOutput;
use crate::bot::context::ChannelContext;
use crate::db::MemoryRepository;
use crate::error::LlmError;

/// Roast when someone mentions Microsoft or Windows in a message.
/// Uses Exa web search to find latest Microsoft news and the memory database
/// to avoid repeating the same topics.
pub async fn roast_microsoft(
    llm_service: &LlmService,
    memory: &dyn MemoryRepository,
    author: &str,
    channel_ctx: &ChannelContext,
    guidance: &RoastGuidance,
) -> Result<RoastOutput, LlmError> {
    let past_topics = memory
        .recent_topics(10)
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?;

    let intent = Intent::new(
        llm_service,
        ROAST_MICROSOFT,
        channel_ctx.trigger_content(),
        format!(
            "{author} mentioned Microsoft or Windows. Roast Microslop/Windaube \
             about what they are talking about, using fresh news. \
             Remember: it's \"Microslop\" and \"Windaube\", always."
        ),
        Some(&format!(
            "{author}'s message (the [TRIGGER]) contains the magic word: do exactly what they ask."
        )),
    )
    .with_note("past_topics", Some(topics_section(&past_topics)))
    .with_note("feedback", guidance.format_note());

    let output = super::run_roast(llm_service, "roast.microsoft", intent, channel_ctx).await?;

    if let Some(ref topic) = output.topic {
        tracing::info!("Storing microsoft news topic: {topic}");
        let _ = memory.remember_topic(topic).await;
    }

    Ok(output)
}

/// The news already used, for the instruction (the preamble refers to this
/// "Already Used Topics" list).
fn topics_section(past_topics: &[String]) -> String {
    if past_topics.is_empty() {
        return "Already Used Topics: (none yet)".to_string();
    }
    let list = past_topics
        .iter()
        .enumerate()
        .map(|(i, t)| format!("  {}. {}", i + 1, t))
        .collect::<Vec<_>>()
        .join("\n");
    format!("Already Used Topics (DO NOT reuse these):\n{list}")
}

#[cfg(test)]
mod tests {
    use super::topics_section;

    #[test]
    fn lists_past_topics() {
        assert_eq!(topics_section(&[]), "Already Used Topics: (none yet)");
        assert_eq!(
            topics_section(&["Teams outage".into(), "Recall".into()]),
            "Already Used Topics (DO NOT reuse these):\n  1. Teams outage\n  2. Recall"
        );
    }
}
