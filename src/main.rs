mod agents;
mod bot;
pub mod config;
pub mod db;
pub mod error;
pub mod fixers;
pub mod models;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dotenvy::dotenv;
use poise::serenity_prelude as serenity;

use agents::llm::LlmService;
use bot::Data;
use config::Config;
use db::sql::SqlMemoryRepository;

#[tokio::main]
async fn main() -> Result<(), BotError> {
    dotenv().ok();
    init_logs();
    tracing::info!("Starting some-roast-bot v{}", env!("CARGO_PKG_VERSION"));

    let config = Arc::new(Config::from_env()?);
    if std::env::var_os("PROD").is_some() {
        tracing::warn!("PROD is ignored: set STATUS_MESSAGE to change the Discord status");
    }
    if std::env::var_os("VISION_MODEL_NAME").is_some() {
        tracing::warn!("VISION_MODEL_NAME is ignored: MODEL_NAME receives the images directly");
    }
    let memory = Arc::new(
        SqlMemoryRepository::connect(config.database_url.as_deref(), &config.memory_db_path)
            .await?,
    );
    let llm_service = Arc::new(LlmService::new(&config));
    let pipeline = bot::handlers::build_pipeline();

    let token = config.discord_token.clone();
    let intents =
        serenity::GatewayIntents::non_privileged() | serenity::GatewayIntents::MESSAGE_CONTENT;

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![
                bot::commands::ask(),
                bot::commands::config(),
                bot::commands::fix(),
                bot::commands::lore(),
                bot::commands::prompt(),
                bot::commands::research(),
                bot::commands::stats(),
            ],
            event_handler: |ctx, event, framework, data| {
                Box::pin(bot::handlers::event_handler(ctx, event, framework, data))
            },
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            Box::pin(async move {
                tracing::info!(
                    "Registering commands: {:?}",
                    framework
                        .options()
                        .commands
                        .iter()
                        .map(|c| &c.name)
                        .collect::<Vec<_>>()
                );
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                tracing::info!("Commands registered successfully");

                ctx.data
                    .write()
                    .await
                    .insert::<bot::MemoryKey>(memory.clone());

                ctx.set_activity(Some(serenity::ActivityData::custom(
                    config.status_message.clone(),
                )));

                Ok(Data {
                    memory,
                    llm_service,
                    pipeline,
                    config_channel: serenity::ChannelId::new(config::config_channel_id()),
                    coach_auto_threshold: config.coach_auto_threshold,
                    coach_running: Arc::new(AtomicBool::new(false)),
                })
            })
        })
        .build();

    serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .await?
        .start()
        .await?;

    Ok(())
}

// Re-export BotError at crate root for convenience
pub use error::BotError;

/// Default log filter when RUST_LOG is unset: the bot at info (one roast
/// reads as a story: request, intent, turns, tool calls, output), rig and
/// rmcp only from warn (they dump whole tool results and server info).
/// `RUST_LOG=info,some_roast_bot=debug` adds the system prompt and the full
/// user message; `some_roast_bot=trace` every request message and tool result.
pub const DEFAULT_LOG_FILTER: &str = "info,rig=warn,rmcp=warn";

fn init_logs() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(DEFAULT_LOG_FILTER));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
