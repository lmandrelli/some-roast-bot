pub mod commands;
pub mod context;
pub mod handler;
pub mod handlers;
pub mod pipeline;
pub mod utils;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::agents::llm::LlmService;
use crate::bot::pipeline::HandlerPipeline;
use crate::db::MemoryRepository;
use crate::error::BotError;

pub struct Data {
    pub memory: Arc<dyn MemoryRepository>,
    pub llm_service: Arc<LlmService>,
    pub pipeline: HandlerPipeline,
    /// The only channel where /config and /prompt edits are accepted.
    pub config_channel: poise::serenity_prelude::ChannelId,
    /// Newly rated roasts needed to trigger automatic coach evolution (`0` = disabled).
    pub coach_auto_threshold: usize,
    /// Prevents concurrent automatic coach evolutions.
    pub coach_running: Arc<AtomicBool>,
}

/// Key of the memory repository in the serenity `TypeMap`, so the channel
/// context can read the channel descriptions without new parameters.
pub struct MemoryKey;

impl poise::serenity_prelude::prelude::TypeMapKey for MemoryKey {
    type Value = Arc<dyn MemoryRepository>;
}

/// The description stored with /config for a channel, if any.
pub async fn stored_channel_description(
    ctx: &poise::serenity_prelude::Context,
    channel_id: poise::serenity_prelude::ChannelId,
) -> Option<String> {
    let memory = ctx.data.read().await.get::<MemoryKey>().cloned()?;
    match memory
        .get_channel_description(&channel_id.to_string())
        .await
    {
        Ok(description) => description,
        Err(error) => {
            tracing::warn!("Channel description unavailable: {error}");
            None
        }
    }
}

pub type Error = BotError;
pub type Context<'a> = poise::Context<'a, Data, Error>;
