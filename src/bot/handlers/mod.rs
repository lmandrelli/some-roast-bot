use std::sync::Arc;
use std::sync::atomic::Ordering;

use chrono::{Duration, Utc};
use poise::serenity_prelude::{self as serenity, FullEvent};

use crate::agents::feedback::{RoastGuidance, format_transcript_snapshot};
use crate::agents::llm::LlmService;
use crate::agents::roast::RoastOutput;
use crate::bot::Data;
use crate::bot::context::ChannelContext;
use crate::bot::handler::{HandlerContext, RoastFeedbackMeta};
use crate::bot::pipeline::HandlerPipeline;
use crate::bot::utils;
use crate::db::RoastRecord;
use crate::error::BotError;

mod channel;
mod microsoft;
mod quoi;
mod social_link;
mod truth;

use channel::ChannelHandler;
use microsoft::MicrosoftHandler;
use quoi::QuoiHandler;
use social_link::SocialLinkHandler;
use truth::TruthHandler;

/// Window during which non-trigger human messages in the same channel are
/// captured as follow-up reactions to the latest bot roast.
const FOLLOWUP_WINDOW_MINS: i64 = 5;

/// Build the default handler pipeline.
pub fn build_pipeline() -> HandlerPipeline {
    let mut pipeline = HandlerPipeline::new();
    pipeline.register(Box::new(SocialLinkHandler));
    pipeline.register(Box::new(QuoiHandler));
    pipeline.register(Box::new(MicrosoftHandler));
    pipeline.register(Box::new(TruthHandler));
    pipeline.register(Box::new(ChannelHandler));
    pipeline
}

/// Build feedback tracking metadata from a roast agent's output and context.
pub(crate) fn build_feedback_meta(
    agent_type: &'static str,
    llm_service: &LlmService,
    channel_ctx: &ChannelContext,
    guidance: &RoastGuidance,
    output: &RoastOutput,
) -> RoastFeedbackMeta {
    let target_analysis = (!output.extra.is_empty())
        .then(|| serde_json::Value::Object(output.extra.clone()).to_string());
    RoastFeedbackMeta {
        agent_type,
        register: output.register.clone(),
        model_name: llm_service.model_name().to_string(),
        prompt_version: guidance.prompt_version,
        transcript: format_transcript_snapshot(channel_ctx),
        trigger_text: channel_ctx.trigger_content().unwrap_or("").to_string(),
        target_analysis,
    }
}

/// Score a Discord reaction emoji for roast feedback.
///
/// Explicit votes: 👍 (+1), 👎 (-1).
/// Spontaneous reactions: 😂/🤣/💀/🔥/😭 (+2), 😬/🤡/🤮 (-2).
pub fn reaction_score(emoji: &str) -> Option<i64> {
    match emoji {
        "👍" => Some(1),
        "👎" => Some(-1),
        "😂" | "🤣" | "💀" | "🔥" | "😭" => Some(2),
        "😬" | "🤡" | "🤮" => Some(-2),
        _ => None,
    }
}

/// Return `true` when the incoming message is a reply to one of the
/// bot's own transformed social-link posts (either the `<@id> posted :`
/// header or the fixed-URL message) that pings the bot only because Discord
/// pings the author of a replied message.
///
/// Used by the mention-based roast handlers to ignore those automatic
/// pings. A reply whose text tags the bot explicitly is still handled.
pub fn is_reply_to_social_link(ctx: &HandlerContext<'_>) -> bool {
    let Some(replied) = ctx.message.referenced_message.as_ref() else {
        return false;
    };
    is_auto_ping_on_social_link(
        replied.author.id,
        &replied.content,
        &ctx.message.content,
        ctx.bot_id,
    )
}

fn is_auto_ping_on_social_link(
    replied_author: serenity::UserId,
    replied_content: &str,
    content: &str,
    bot_id: serenity::UserId,
) -> bool {
    let is_repost = replied_author == bot_id
        && (crate::fixers::contains_fixed_link(replied_content)
            || replied_content.trim().ends_with("posted :"));
    is_repost && !tags_explicitly(content, bot_id)
}

/// The text itself mentions the bot (`<@id>` or `<@!id>`), as opposed to
/// the ping Discord adds to a reply.
fn tags_explicitly(content: &str, bot_id: serenity::UserId) -> bool {
    content.contains(&format!("<@{bot_id}>")) || content.contains(&format!("<@!{bot_id}>"))
}

/// Poise event handler that listens for messages and reactions.
pub async fn event_handler(
    ctx: &serenity::Context,
    event: &FullEvent,
    _framework: poise::FrameworkContext<'_, Data, BotError>,
    data: &Data,
) -> Result<(), BotError> {
    match event {
        FullEvent::Message { new_message } => {
            handle_message(ctx, new_message, data).await?;
        }
        FullEvent::ReactionAdd { add_reaction } => {
            handle_reaction_change(ctx, add_reaction, data, true).await?;
        }
        FullEvent::ReactionRemove { removed_reaction } => {
            handle_reaction_change(ctx, removed_reaction, data, false).await?;
        }
        _ => {}
    }

    Ok(())
}

async fn handle_message(
    ctx: &serenity::Context,
    new_message: &serenity::Message,
    data: &Data,
) -> Result<(), BotError> {
    // Ignore messages from bots to avoid loops
    if new_message.author.bot {
        return Ok(());
    }

    let mentions_me = new_message.mentions_me(&ctx.http).await.unwrap_or(false);
    let bot_id = ctx.cache.current_user().id;

    let handler_ctx = HandlerContext {
        serenity_ctx: ctx,
        message: new_message,
        mentions_me,
        bot_id,
        memory: Arc::clone(&data.memory),
        llm_service: Arc::clone(&data.llm_service),
    };

    // Capture immediate human follow-up reactions to a recent bot roast so the
    // Coach agent sees *why* people liked or disliked a joke.
    record_followup_if_relevant(new_message, data).await;

    // Gate the typing indicator: only show it if a handler will actually respond.
    // This restores the v0.2.x behaviour where the bot stayed silent on unrelated messages.
    if !data.pipeline.has_match(&handler_ctx).await {
        return Ok(());
    }

    // Show typing indicator while generating response
    let typing = new_message.channel_id.start_typing(&ctx.http);

    let result = data.pipeline.run(&handler_ctx).await;

    // Stop typing
    drop(typing);

    match result {
        Ok(Some(reply)) => {
            if !reply.text.is_empty() {
                let safe =
                    utils::sanitize_mentions(ctx, new_message.guild_id, bot_id, &reply.text).await;
                let sent =
                    utils::send_roast(ctx, new_message.channel_id, &safe.text, &safe.allowed_users)
                        .await?;
                if let (Some(meta), Some(last_msg)) = (reply.feedback, sent.last()) {
                    utils::add_feedback_reactions(ctx, last_msg).await;
                    let record = RoastRecord {
                        bot_message_id: last_msg.id.to_string(),
                        channel_id: new_message.channel_id.to_string(),
                        trigger_message_id: new_message.id.to_string(),
                        triggerer_id: new_message.author.id.to_string(),
                        agent_type: meta.agent_type.to_string(),
                        register: meta.register,
                        model_name: meta.model_name,
                        prompt_version: meta.prompt_version,
                        transcript: meta.transcript,
                        trigger_text: meta.trigger_text,
                        target_analysis: meta.target_analysis,
                        response: safe.text,
                    };
                    if let Err(e) = data.memory.record_roast_history(&record).await {
                        tracing::warn!(
                            msg_id = %last_msg.id,
                            error = %e,
                            "failed to record roast history"
                        );
                    }
                }
            }
        }
        Ok(None) => {
            // No handler matched — nothing to do
        }
        Err(e) => {
            tracing::error!("Roast failed: {:?}", e);
            let error_response = crate::error::bot_error_response(&e);
            new_message.reply(&ctx.http, &error_response).await?;
        }
    }

    Ok(())
}

async fn record_followup_if_relevant(message: &serenity::Message, data: &Data) {
    let trimmed = message.content.trim();
    if trimmed.is_empty() {
        return;
    }

    let author = message
        .author
        .global_name
        .as_deref()
        .unwrap_or(message.author.name.as_str());
    let line = format!("{author}: {trimmed}");

    // 1. Direct reply to a tracked bot roast (any age).
    if let Some(ref_msg) = message.referenced_message.as_deref() {
        let ref_id = ref_msg.id.to_string();
        if data
            .memory
            .has_roast_history(&ref_id)
            .await
            .unwrap_or(false)
        {
            if let Err(e) = data.memory.append_roast_followup(&ref_id, &line).await {
                tracing::debug!("Could not append reply follow-up: {e}");
            }
            return;
        }
    }

    // 2. Otherwise, check if a roast was posted in this channel within the last 5 minutes.
    let since = (Utc::now() - Duration::minutes(FOLLOWUP_WINDOW_MINS)).to_rfc3339();
    if let Ok(Some(recent_bot_msg_id)) = data
        .memory
        .latest_roast_in_channel(&message.channel_id.to_string(), &since)
        .await
        && let Err(e) = data
            .memory
            .append_roast_followup(&recent_bot_msg_id, &line)
            .await
    {
        tracing::debug!("Could not append channel follow-up: {e}");
    }
}

async fn handle_reaction_change(
    ctx: &serenity::Context,
    reaction: &serenity::Reaction,
    data: &Data,
    added: bool,
) -> Result<(), BotError> {
    let bot_id = ctx.cache.current_user().id;
    let Some(user_id) = reaction.user_id else {
        return Ok(());
    };
    if user_id == bot_id {
        return Ok(());
    }
    let serenity::ReactionType::Unicode(emoji) = &reaction.emoji else {
        return Ok(());
    };
    let Some(score) = reaction_score(emoji) else {
        return Ok(());
    };

    let msg_id = reaction.message_id.to_string();
    if !data.memory.has_roast_history(&msg_id).await? {
        return Ok(());
    }

    if added {
        data.memory
            .upsert_feedback(&msg_id, &user_id.to_string(), emoji, score)
            .await?;
        tracing::info!(
            msg_id = %msg_id,
            user_id = %user_id,
            emoji = %emoji,
            score,
            "recorded roast feedback"
        );
        maybe_spawn_auto_evolve(data).await;
    } else {
        data.memory
            .remove_feedback(&msg_id, &user_id.to_string(), emoji)
            .await?;
        tracing::info!(
            msg_id = %msg_id,
            user_id = %user_id,
            emoji = %emoji,
            "removed roast feedback"
        );
    }

    Ok(())
}

/// If enough newly rated roasts have accumulated since the last evolution,
/// run the Coach agent once in the background without blocking the gateway.
async fn maybe_spawn_auto_evolve(data: &Data) {
    if data.coach_auto_threshold == 0 {
        return;
    }
    let since = data
        .memory
        .get_active_prompt_lessons()
        .await
        .ok()
        .flatten()
        .map(|l| l.created_at);
    let newly_rated = data
        .memory
        .count_rated_roasts_since(since.as_deref())
        .await
        .unwrap_or(0);
    if newly_rated < data.coach_auto_threshold as i64 {
        return;
    }
    if data
        .coach_running
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let llm = Arc::clone(&data.llm_service);
    let memory = Arc::clone(&data.memory);
    let running = Arc::clone(&data.coach_running);
    tokio::spawn(async move {
        let res = crate::agents::coach::evolve_prompt(&llm, memory.as_ref(), "auto").await;
        running.store(false, Ordering::Release);
        match res {
            Ok(report) => tracing::info!(
                version = report.lesson.version,
                summary = %report.lesson.summary,
                model = %report.model_used,
                "auto prompt evolution completed"
            ),
            Err(e) => tracing::warn!(error = %e, "auto prompt evolution failed"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOT: serenity::UserId = serenity::UserId::new(999);
    const FRIEND: serenity::UserId = serenity::UserId::new(1);

    #[test]
    fn reply_pings_on_conversions_are_ignored_unless_the_bot_is_tagged() {
        let link = "https://kkinstagram.com/reel/ABC";
        let header = "<@1> posted :";
        for replied in [link, header] {
            assert!(is_auto_ping_on_social_link(BOT, replied, "mdr", BOT));
            assert!(!is_auto_ping_on_social_link(
                BOT,
                replied,
                "<@999> roast ce post",
                BOT
            ));
            assert!(!is_auto_ping_on_social_link(BOT, replied, "<@!999> .", BOT));
            // Tagging someone else is not tagging the bot.
            assert!(is_auto_ping_on_social_link(
                BOT,
                replied,
                "<@9990> lol",
                BOT
            ));
        }
        // Other replies to the bot, or to a friend's link, are not concerned.
        assert!(!is_auto_ping_on_social_link(BOT, "bien vu", "mdr", BOT));
        assert!(!is_auto_ping_on_social_link(FRIEND, link, "mdr", BOT));
    }

    #[test]
    fn scores_explicit_and_spontaneous_reactions() {
        assert_eq!(reaction_score("👍"), Some(1));
        assert_eq!(reaction_score("👎"), Some(-1));
        assert_eq!(reaction_score("😂"), Some(2));
        assert_eq!(reaction_score("💀"), Some(2));
        assert_eq!(reaction_score("😬"), Some(-2));
        assert_eq!(reaction_score("👀"), None);
    }
}
