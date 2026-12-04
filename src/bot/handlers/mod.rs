use std::sync::Arc;

use poise::serenity_prelude::{self as serenity, FullEvent};

use crate::bot::Data;
use crate::bot::handler::HandlerContext;
use crate::bot::pipeline::HandlerPipeline;
use crate::bot::utils;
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

/// Poise event handler that listens for messages and dispatches through the handler pipeline.
pub async fn event_handler(
    ctx: &serenity::Context,
    event: &FullEvent,
    _framework: poise::FrameworkContext<'_, Data, BotError>,
    data: &Data,
) -> Result<(), BotError> {
    if let FullEvent::Message { new_message } = event {
        // Ignore messages from bots to avoid loops
        if new_message.author.bot {
            return Ok(());
        }

        let mentions_me = new_message.mentions_me(&ctx.http).await.unwrap_or(false);
        let bot_id = ctx.http.get_current_user().await?.id;

        let handler_ctx = HandlerContext {
            serenity_ctx: ctx,
            message: new_message,
            mentions_me,
            bot_id,
            memory: Arc::clone(&data.memory),
            llm_service: Arc::clone(&data.llm_service),
        };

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
            Ok(Some(response)) => {
                if !response.is_empty() {
                    let safe =
                        utils::sanitize_mentions(ctx, new_message.guild_id, bot_id, &response)
                            .await;
                    utils::send_roast(ctx, new_message.channel_id, &safe.text, &safe.allowed_users)
                        .await?;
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
    }

    Ok(())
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
}
