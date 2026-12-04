use crate::{
    agents::{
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
) -> Result<RoastOutput, LlmError> {
    super::run_roast(llm, "roast.channel", intent(llm, context), context).await
}

/// The preamble and instruction of a channel roast.
fn intent(llm: &LlmService, context: &ChannelContext) -> Intent {
    Intent::new(
        llm,
        ROAST_GENERAL,
        context.trigger_content(),
        "Roast what the [TRIGGER] asks for, following HOW TO PICK THE TARGET.",
        Some(MAGIC_WORD_INSTRUCTION),
    )
    .with_note("reply_hint", super::reply_hint(context))
    .with_note("register", Some(super::register::note(register())))
}

/// The humour register of this roast, drawn at random and logged.
fn register() -> &'static super::register::Register {
    let register = super::register::draw();
    tracing::info!(register = register.name, "humour register");
    register
}
