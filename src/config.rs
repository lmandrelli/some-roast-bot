use std::path::PathBuf;

/// The #moderator-only channel of "MEMES de TN (v2)", where /config works.
pub const DEFAULT_CONFIG_CHANNEL_ID: u64 = 1451620015991427117;

#[derive(Debug, Clone)]
pub struct Config {
    pub discord_token: String,
    pub openai_api_key: String,
    pub openai_base_url: String,
    pub model_name: String,
    /// OpenRouter provider endpoints allowed for `model_name`, tried in order
    /// with no fallback to others. Empty: OpenRouter picks.
    pub model_providers: Vec<String>,
    /// OpenRouter `reasoning.effort`; `None` leaves the model's default.
    pub reasoning_effort: Option<String>,
    pub status_message: String,
    pub memory_db_path: PathBuf,
    pub database_url: Option<String>,
    pub magic_word: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("Missing required environment variable: {0}")]
    MissingVar(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let discord_token = std::env::var("DISCORD_TOKEN")
            .map_err(|_| ConfigError::MissingVar("DISCORD_TOKEN".into()))?;

        let openai_api_key = std::env::var("OPENAI_API_KEY")
            .map_err(|_| ConfigError::MissingVar("OPENAI_API_KEY".into()))?;

        let openai_base_url = std::env::var("OPENAI_BASE_URL")
            .unwrap_or_else(|_| "https://openrouter.ai/api/v1".to_string());

        let model_name = std::env::var("MODEL_NAME")
            .ok()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| ConfigError::MissingVar("MODEL_NAME".into()))?;

        let model_providers =
            parse_providers(&std::env::var("MODEL_PROVIDERS").unwrap_or_default());

        let reasoning_effort = parse_reasoning_effort(std::env::var("REASONING_EFFORT").ok());

        let status_message = std::env::var("STATUS_MESSAGE")
            .ok()
            .filter(|message| !message.is_empty())
            .unwrap_or_else(|| "don't try to talk about Microslop".to_string());

        let memory_db_path = std::env::var("MEMORY_DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("data/memory.db"));

        let database_url = std::env::var("DATABASE_URL")
            .ok()
            .filter(|url| !url.is_empty());

        let magic_word = std::env::var("MAGIC_WORD")
            .unwrap_or_else(|_| "magic".to_string())
            .to_lowercase();

        Ok(Config {
            discord_token,
            openai_api_key,
            openai_base_url,
            model_name,
            model_providers,
            reasoning_effort,
            status_message,
            memory_db_path,
            database_url,
            magic_word,
        })
    }
}

/// `REASONING_EFFORT`: "high" when unset; "default" (or empty) leaves the
/// model's own reasoning, which GLM 5.3 Flash can stretch to minutes.
pub fn parse_reasoning_effort(value: Option<String>) -> Option<String> {
    match value.as_deref().map(str::trim) {
        None => Some("high".into()),
        Some("" | "default") => None,
        Some(effort) => Some(effort.to_lowercase()),
    }
}

/// The only channel where /config is accepted: `CONFIG_CHANNEL_ID`, or
/// #moderator-only when unset or invalid.
pub fn config_channel_id() -> u64 {
    std::env::var("CONFIG_CHANNEL_ID")
        .ok()
        .and_then(|id| id.trim().parse().ok())
        .filter(|id| *id != 0)
        .unwrap_or(DEFAULT_CONFIG_CHANNEL_ID)
}

/// Split a comma-separated provider list, dropping blanks.
fn parse_providers(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_providers;

    #[test]
    fn reasoning_effort_defaults_to_high_and_default_leaves_the_model() {
        assert_eq!(super::parse_reasoning_effort(None).as_deref(), Some("high"));
        assert_eq!(super::parse_reasoning_effort(Some("default".into())), None);
        assert_eq!(super::parse_reasoning_effort(Some(" ".into())), None);
        assert_eq!(
            super::parse_reasoning_effort(Some("Medium".into())).as_deref(),
            Some("medium")
        );
    }

    #[test]
    fn parses_provider_list() {
        assert_eq!(
            parse_providers(" z-ai/fp8, fireworks ,,"),
            vec!["z-ai/fp8".to_string(), "fireworks".to_string()]
        );
        assert!(parse_providers("").is_empty());
    }
}
