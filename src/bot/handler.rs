use std::sync::Arc;

use async_trait::async_trait;
use poise::serenity_prelude as serenity;

use crate::agents::llm::LlmService;
use crate::db::MemoryRepository;
use crate::error::BotError;

/// Metadata attached to a tracked LLM roast reply so reactions and follow-up
/// messages can be linked back to the exact context and prompt that produced it.
#[derive(Debug, Clone)]
pub struct RoastFeedbackMeta {
    pub agent_type: &'static str,
    pub register: Option<String>,
    pub model_name: String,
    pub prompt_version: i64,
    pub transcript: String,
    pub trigger_text: String,
    pub target_analysis: Option<String>,
}

/// Output of a [`MessageHandler`]: the Discord text to send and optional
/// feedback metadata (present for LLM roasts, absent for `-feur` / social links).
#[derive(Debug, Clone)]
pub struct HandlerReply {
    pub text: String,
    pub feedback: Option<RoastFeedbackMeta>,
}

impl HandlerReply {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            feedback: None,
        }
    }

    pub fn tracked(text: impl Into<String>, meta: RoastFeedbackMeta) -> Self {
        Self {
            text: text.into(),
            feedback: Some(meta),
        }
    }
}

/// Context passed to every message handler.
pub struct HandlerContext<'a> {
    pub serenity_ctx: &'a serenity::Context,
    pub message: &'a serenity::Message,
    pub mentions_me: bool,
    pub bot_id: serenity::UserId,
    pub memory: Arc<dyn MemoryRepository>,
    pub llm_service: Arc<LlmService>,
}

/// Trait for passive or mention-based message handlers.
///
/// Handlers are checked in ascending `priority` order.
/// `can_handle` is a cheap filter; `handle` does the actual work.
///
/// **Important**: the pipeline runs handlers in priority order and **exactly one**
/// handler is executed per message — the first whose `can_handle` returns `true`.
#[async_trait]
pub trait MessageHandler: Send + Sync {
    fn name(&self) -> &'static str;

    /// Lower values run first.
    fn priority(&self) -> u8;

    /// Quick check without side effects or expensive I/O.
    async fn can_handle(&self, ctx: &HandlerContext<'_>) -> bool;

    /// Execute the handler.
    ///
    /// - `Ok(Some(reply))` → the bot will post `reply.text` (if non-empty) and attach feedback tracking when set
    /// - `Ok(None)`        → the handler did not produce a reply
    /// - `Err(e)`          → an error occurred
    async fn handle(&self, ctx: &HandlerContext<'_>) -> Result<Option<HandlerReply>, BotError>;
}
