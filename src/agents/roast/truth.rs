use crate::{
    agents::{
        intent::Intent,
        llm::LlmService,
        preambles::{MAGIC_WORD_INSTRUCTION, ROAST_TRUTH},
        roast::RoastOutput,
    },
    bot::context::ChannelContext,
    error::LlmError,
};

pub async fn roast_truth(
    llm: &LlmService,
    context: &ChannelContext,
) -> Result<RoastOutput, LlmError> {
    let intent = Intent::new(
        llm,
        ROAST_TRUTH,
        context.trigger_content(),
        "Verify and answer the claim requested by the trigger.",
        Some(MAGIC_WORD_INSTRUCTION),
    )
    .with_note("reply_hint", super::reply_hint(context));
    super::run_roast(llm, "roast.truth", intent, context).await
}
