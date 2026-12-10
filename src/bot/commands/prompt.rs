//! `/prompt` — inspect and evolve the bot's learned humour playbook (moderators only).

use std::sync::atomic::Ordering;

use poise::serenity_prelude as serenity;

use crate::agents::coach::{self, MAX_LESSONS_CHARS};
use crate::agents::roast::register;
use crate::bot::{Context, Error};

/// Inspect or evolve the bot's learned humour notes (moderators only)
#[poise::command(
    slash_command,
    guild_only,
    subcommands("show", "evolve", "history", "rollback", "set"),
    subcommand_required
)]
pub async fn prompt(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

/// Show active learned humour notes and register bandit stats
#[poise::command(slash_command, guild_only)]
async fn show(ctx: Context<'_>) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let memory = ctx.data().memory.as_ref();
    let active = memory.get_active_prompt_lessons().await?;
    let scores = memory.get_register_scores().await?;
    let rated_total = memory.count_rated_roasts_since(None).await.unwrap_or(0);

    let mut out = String::new();
    match active {
        Some(lesson) => {
            out.push_str(&format!(
                "**Notes d'humour actives (v{})** — {} roasts notés, par `{}`\n*{}*\n{}\n\n",
                lesson.version,
                lesson.source_count,
                lesson.created_by,
                lesson.summary,
                lesson.content
            ));
        }
        None => {
            out.push_str(
                "**Notes d'humour actives :** aucune (prompt de base). Utilise `/prompt evolve` après quelques 👍/👎.\n\n",
            );
        }
    }

    let weights = register::compute_weights(&scores);
    let total_weight: f64 = weights.iter().sum();
    out.push_str(&format!(
        "**Bandit des registres** ({rated_total} roasts notés au total) :\n"
    ));
    for (reg, w) in register::REGISTERS.iter().zip(weights.iter()) {
        let pct = (w / total_weight) * 100.0;
        let stats = scores
            .iter()
            .find(|s| s.register == reg.name)
            .map(|s| {
                format!(
                    "score {:+}, {} notés ({}👍 / {}👎)",
                    s.total_score, s.rated_count, s.positive_count, s.negative_count
                )
            })
            .unwrap_or_else(|| "pas encore noté".into());
        out.push_str(&format!("- `{}` ({pct:.0}%) — {stats}\n", reg.name));
    }

    reply_ephemeral(ctx, out).await
}

/// Run the Coach agent now to evolve humour notes from recent 👍/👎 feedback
#[poise::command(slash_command, guild_only)]
async fn evolve(ctx: Context<'_>) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    if ctx
        .data()
        .coach_running
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return reply_ephemeral(
            ctx,
            "Une évolution du coach est déjà en cours, réessaie dans un instant.".into(),
        )
        .await;
    }

    ctx.defer_ephemeral().await?;

    let triggered_by = ctx.author().id.to_string();
    let result = coach::evolve_prompt(
        &ctx.data().llm_service,
        ctx.data().memory.as_ref(),
        &triggered_by,
    )
    .await;
    ctx.data().coach_running.store(false, Ordering::Release);

    let reply = match result {
        Ok(report) => {
            let mut text = format!(
                "**Nouvelle version v{} enregistrée** (modèle `{}` — {} roasts analysés)\n*{}*\n\n{}",
                report.lesson.version,
                report.model_used,
                report.lesson.source_count,
                report.lesson.summary,
                report.lesson.content
            );
            if !report.lore_updated.is_empty() {
                text.push_str("\n\n**Lore mis à jour :**\n");
                for (topic, note) in report.lore_updated {
                    text.push_str(&format!("- `{topic}` : {note}\n"));
                }
            }
            text
        }
        Err(e) => format!("Échec de l'évolution : {e}"),
    };

    reply_ephemeral(ctx, reply).await
}

/// List previous versions of the learned humour notes
#[poise::command(slash_command, guild_only)]
async fn history(ctx: Context<'_>) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let rows = ctx.data().memory.list_prompt_lessons(10).await?;
    if rows.is_empty() {
        return reply_ephemeral(ctx, "Aucune version enregistrée pour l'instant.".into()).await;
    }
    let lines = rows
        .iter()
        .map(|r| {
            let active = if r.active == 1 { " **(active)**" } else { "" };
            let date = r.created_at.get(..10).unwrap_or(&r.created_at);
            format!(
                "- **v{}**{active} ({date}, {} roasts, `{}`) : {}",
                r.version, r.source_count, r.created_by, r.summary
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    reply_ephemeral(ctx, lines).await
}

/// Roll back to a previous version (or 0 to disable learned notes)
#[poise::command(slash_command, guild_only)]
async fn rollback(
    ctx: Context<'_>,
    #[description = "Version number to activate (0 = disable learned notes)"] version: i64,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let reply = if version <= 0 {
        ctx.data().memory.disable_prompt_lessons().await?;
        "Notes apprises désactivées : retour au prompt de base.".into()
    } else if ctx.data().memory.activate_prompt_version(version).await? {
        format!("Version **v{version}** réactivée.")
    } else {
        format!("La version v{version} n'existe pas.")
    };
    reply_ephemeral(ctx, reply).await
}

/// Manually set custom humour notes (creates a new active version)
#[poise::command(slash_command, guild_only)]
async fn set(
    ctx: Context<'_>,
    #[description = "Humour notes (bullet points, max 1200 chars)"]
    #[max_length = 1200]
    notes: String,
) -> Result<(), Error> {
    if !in_config_channel(ctx).await? {
        return Ok(());
    }
    let trimmed = notes.trim();
    if trimmed.is_empty() {
        return reply_ephemeral(
            ctx,
            "Notes vides : utilise `/prompt rollback 0` pour désactiver les notes.".into(),
        )
        .await;
    }
    if trimmed.chars().count() > MAX_LESSONS_CHARS {
        return reply_ephemeral(
            ctx,
            format!("Notes trop longues ({MAX_LESSONS_CHARS} caractères max)."),
        )
        .await;
    }
    let saved = ctx
        .data()
        .memory
        .save_prompt_lessons(
            trimmed,
            "Édition manuelle via /prompt set",
            0,
            &ctx.author().id.to_string(),
        )
        .await?;
    reply_ephemeral(
        ctx,
        format!(
            "Version **v{}** enregistrée manuellement :\n{}",
            saved.version, saved.content
        ),
    )
    .await
}

async fn in_config_channel(ctx: Context<'_>) -> Result<bool, Error> {
    let allowed = ctx.data().config_channel;
    if ctx.channel_id() == allowed {
        return Ok(true);
    }
    reply_ephemeral(ctx, format!("/prompt ne marche que dans <#{allowed}>.")).await?;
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
        let cmd = prompt();
        let names: Vec<_> = cmd.subcommands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["show", "evolve", "history", "rollback", "set"]);
    }
}
