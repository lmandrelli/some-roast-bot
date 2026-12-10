//! `/lore` — manage server running gags and member notes injected into roasts.

use poise::serenity_prelude as serenity;

use crate::agents::coach::normalize_lore_topic;
use crate::bot::{Context, Error};

const MAX_LORE_NOTE_CHARS: usize = 240;

/// Server running gags and lore remembered by the bot
#[poise::command(
    slash_command,
    guild_only,
    subcommands("list", "set", "remove"),
    subcommand_required
)]
pub async fn lore(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// List every running gag / lore entry
#[poise::command(slash_command, guild_only)]
async fn list(ctx: Context<'_>) -> Result<(), Error> {
    let entries = ctx.data().memory.list_lore().await?;
    if entries.is_empty() {
        return reply_ephemeral(ctx, "Aucun lore enregistré pour l'instant.".into()).await;
    }
    let lines = entries
        .iter()
        .map(|e| format!("- `{}` : {}", e.topic, e.note))
        .collect::<Vec<_>>()
        .join("\n");
    reply_ephemeral(ctx, format!("**Lore du serveur :**\n{lines}")).await
}

/// Add or update a server running gag (moderators only)
#[poise::command(slash_command, guild_only)]
async fn set(
    ctx: Context<'_>,
    #[description = "Topic or member name (e.g. rom100main, deepseek)"]
    #[max_length = 64]
    topic: String,
    #[description = "Short 1-line running gag or context note (max 240 chars)"]
    #[max_length = 240]
    note: String,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let key = normalize_lore_topic(&topic);
    let clean_note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    if key.is_empty() || clean_note.is_empty() {
        return reply_ephemeral(ctx, "Le sujet et la note ne peuvent pas être vides.".into()).await;
    }
    if clean_note.chars().count() > MAX_LORE_NOTE_CHARS {
        return reply_ephemeral(
            ctx,
            format!("Note trop longue ({MAX_LORE_NOTE_CHARS} caractères max)."),
        )
        .await;
    }
    ctx.data()
        .memory
        .set_lore(&key, &clean_note, &ctx.author().id.to_string())
        .await?;
    reply_ephemeral(ctx, format!("Lore `{key}` enregistré : {clean_note}")).await
}

/// Remove a server running gag (moderators only)
#[poise::command(slash_command, guild_only)]
async fn remove(
    ctx: Context<'_>,
    #[description = "Topic or member name to delete"] topic: String,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let key = normalize_lore_topic(&topic);
    let removed = ctx.data().memory.delete_lore(&key).await?;
    let reply = if removed {
        format!("Lore `{key}` supprimé.")
    } else {
        format!("Aucune entrée `{key}` trouvée.")
    };
    reply_ephemeral(ctx, reply).await
}

async fn in_config_channel(ctx: Context<'_>) -> Result<bool, Error> {
    let allowed = ctx.data().config_channel;
    if ctx.channel_id() == allowed {
        return Ok(true);
    }
    reply_ephemeral(
        ctx,
        format!("Modifier le lore ne marche que dans <#{allowed}>."),
    )
    .await?;
    Ok(false)
}

async fn reply_ephemeral(ctx: Context<'_>, content: String) -> Result<(), Error> {
    for chunk in crate::bot::utils::split_message(&content) {
        ctx.send(
            poise::CreateReply::default()
                .content(chunk)
                .ephemeral(true)
                .allowed_mentions(serenity::CreateAllowedMentions::new()),
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_tree_has_expected_subcommands() {
        let cmd = lore();
        let names: Vec<_> = cmd.subcommands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["list", "set", "remove"]);
    }
}
