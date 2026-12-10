use crate::{
    agents::{
        feedback::RoastGuidance,
        intent::Intent,
        llm::LlmService,
        preambles::{MAGIC_WORD_INSTRUCTION, ROAST_GENERAL},
        roast::RoastOutput,
    },
    bot::context::ChannelContext,
    error::LlmError,
};

pub async fn roast_channel(
    llm: &LlmService,
    context: &ChannelContext,
    guidance: &RoastGuidance,
) -> Result<RoastOutput, LlmError> {
    let reg = register(guidance);
    let mut output = super::run_roast(
        llm,
        "roast.channel",
        intent(llm, context, guidance, reg),
        context,
    )
    .await?;
    output.register = Some(reg.name.to_string());
    Ok(output)
}

/// The preamble and instruction of a channel roast.
fn intent(
    llm: &LlmService,
    context: &ChannelContext,
    guidance: &RoastGuidance,
    register: &'static super::register::Register,
) -> Intent {
    Intent::new(
        llm,
        ROAST_GENERAL,
        context.trigger_content(),
        "Roast what the [TRIGGER] asks for, following HOW TO PICK THE TARGET.",
        Some(MAGIC_WORD_INSTRUCTION),
    )
    .with_note("reply_hint", super::reply_hint(context))
    .with_note("register", Some(super::register::note(register)))
    .with_note("feedback", guidance.format_note())
}

/// The humour register of this roast, drawn adaptively from server feedback and logged.
fn register(guidance: &RoastGuidance) -> &'static super::register::Register {
    let register = super::register::draw_weighted(&guidance.register_scores);
    tracing::info!(register = register.name, "humour register");
    register
}
