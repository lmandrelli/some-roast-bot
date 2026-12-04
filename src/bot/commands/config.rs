use poise::serenity_prelude as serenity;

use crate::bot::{Context, Error};

/// Longest channel description: it goes on the header line of every prompt.
pub const MAX_DESCRIPTION_CHARS: usize = 300;

/// Channel descriptions given to the model (moderators only)
#[poise::command(
    slash_command,
    guild_only,
    subcommands("show", "set", "clear", "list"),
    subcommand_required
)]
pub async fn config(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Show what the model is told about a channel
#[poise::command(slash_command, guild_only)]
async fn show(
    ctx: Context<'_>,
    #[description = "Channel"]
    #[channel_types("Text", "News", "Forum")]
    channel: serenity::ChannelId,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let reply = match ctx
        .data()
        .memory
        .get_channel_description(&channel.to_string())
        .await?
    {
        Some(description) => format!("<#{channel}> : {description}"),
        None => format!("<#{channel}> n'a pas de description (le topic Discord est utilisé)."),
    };
    reply_ephemeral(ctx, reply).await
}

/// Set what a channel is for
#[poise::command(slash_command, guild_only)]
async fn set(
    ctx: Context<'_>,
    #[description = "Channel"]
    #[channel_types("Text", "News", "Forum")]
    channel: serenity::ChannelId,
    #[description = "What the channel is for (300 characters max)"]
    #[max_length = 300]
    description: String,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let reply = match normalize_description(&description) {
        Ok(description) => {
            ctx.data()
                .memory
                .set_channel_description(
                    &channel.to_string(),
                    &description,
                    &ctx.author().id.to_string(),
                )
                .await?;
            tracing::info!(
                "/config set: {} described {channel} as {description:?}",
                ctx.author().name
            );
            format!("Description de <#{channel}> enregistrée : {description}")
        }
        Err(reason) => reason,
    };
    reply_ephemeral(ctx, reply).await
}

/// Remove a channel's description (the Discord topic is used again)
#[poise::command(slash_command, guild_only)]
async fn clear(
    ctx: Context<'_>,
    #[description = "Channel"]
    #[channel_types("Text", "News", "Forum")]
    channel: serenity::ChannelId,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let removed = ctx
        .data()
        .memory
        .delete_channel_description(&channel.to_string())
        .await?;
    let reply = if removed {
        tracing::info!("/config clear: {} cleared {channel}", ctx.author().name);
        format!("Description de <#{channel}> supprimée.")
    } else {
        format!("<#{channel}> n'avait pas de description.")
    };
    reply_ephemeral(ctx, reply).await
}

/// List every channel description
#[poise::command(slash_command, guild_only)]
async fn list(ctx: Context<'_>) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let rows = ctx.data().memory.list_channel_descriptions().await?;
    if rows.is_empty() {
        return reply_ephemeral(ctx, "Aucune description de salon.".into()).await;
    }
    let lines = rows
        .iter()
        .map(|row| format!("- <#{}> : {}", row.channel_id, row.description))
        .collect::<Vec<_>>()
        .join("\n");
    for chunk in crate::bot::utils::split_message(&lines) {
        reply_ephemeral(ctx, chunk.to_string()).await?;
    }
    Ok(())
}

/// Refuse, with an ephemeral message, outside the configuration channel.
async fn in_config_channel(ctx: Context<'_>) -> Result<bool, Error> {
    let allowed = ctx.data().config_channel;
    if is_config_channel(ctx.channel_id(), allowed) {
        return Ok(true);
    }
    reply_ephemeral(ctx, format!("/config ne marche que dans <#{allowed}>.")).await?;
    Ok(false)
}

fn is_config_channel(channel: serenity::ChannelId, allowed: serenity::ChannelId) -> bool {
    channel == allowed
}

/// One line of at most `MAX_DESCRIPTION_CHARS`, or the reason it is refused.
fn normalize_description(raw: &str) -> Result<String, String> {
    let description = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars = description.chars().count();
    if chars == 0 {
        Err("La description est vide : utilise `/config clear` pour la supprimer.".into())
    } else if chars > MAX_DESCRIPTION_CHARS {
        Err(format!(
            "Description trop longue ({chars} caractères, {MAX_DESCRIPTION_CHARS} max)."
        ))
    } else {
        Ok(description)
    }
}

async fn reply_ephemeral(ctx: Context<'_>, content: String) -> Result<(), Error> {
    ctx.send(
        poise::CreateReply::default()
            .content(content)
            .ephemeral(true)
            .allowed_mentions(serenity::CreateAllowedMentions::new()),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_CONFIG_CHANNEL_ID;

    #[test]
    fn only_the_config_channel_is_accepted() {
        let allowed = serenity::ChannelId::new(DEFAULT_CONFIG_CHANNEL_ID);
        assert!(is_config_channel(allowed, allowed));
        let general = serenity::ChannelId::new(1405856652166565939);
        assert!(!is_config_channel(general, allowed));
    }

    #[test]
    fn descriptions_are_one_trimmed_line() {
        assert_eq!(
            normalize_description("  des memes\n  sur l'IA  ").unwrap(),
            "des memes sur l'IA"
        );
        assert!(normalize_description(" \n ").is_err());
        assert!(normalize_description(&"é".repeat(MAX_DESCRIPTION_CHARS)).is_ok());
        assert!(normalize_description(&"é".repeat(MAX_DESCRIPTION_CHARS + 1)).is_err());
    }

    #[test]
    fn command_tree_has_the_four_subcommands() {
        let command = config();
        let names = command
            .subcommands
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["show", "set", "clear", "list"]);
    }
}
