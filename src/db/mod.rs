pub mod sql;

use async_trait::async_trait;

use crate::error::DbError;

/// What a channel is for, as stored in `channel_descriptions`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ChannelDescription {
    pub channel_id: String,
    pub description: String,
    /// RFC 3339.
    pub updated_at: String,
    /// Discord user id of the last editor, or `seed` for the defaults.
    pub updated_by: String,
}

/// A sent roast stored for feedback tracking and prompt learning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoastRecord {
    pub bot_message_id: String,
    pub channel_id: String,
    pub trigger_message_id: String,
    pub triggerer_id: String,
    pub agent_type: String,
    pub register: Option<String>,
    pub model_name: String,
    pub prompt_version: i64,
    pub transcript: String,
    pub trigger_text: String,
    pub target_analysis: Option<String>,
    pub response: String,
}

/// A stored roast joined with aggregated reaction feedback.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RatedRoast {
    pub bot_message_id: String,
    pub channel_id: String,
    pub agent_type: String,
    pub register: Option<String>,
    pub model_name: String,
    pub prompt_version: i64,
    pub transcript: String,
    pub trigger_text: String,
    pub target_analysis: Option<String>,
    pub response: String,
    pub followup_context: Option<String>,
    pub created_at: String,
    pub net_score: i64,
    pub upvotes: i64,
    pub downvotes: i64,
}

/// Aggregated feedback performance for a humour register.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RegisterScore {
    pub register: String,
    pub total_score: i64,
    pub rated_count: i64,
    pub positive_count: i64,
    pub negative_count: i64,
}

/// Versioned humour playbook learned from server feedback.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PromptLesson {
    pub version: i64,
    pub content: String,
    pub summary: String,
    pub source_count: i64,
    pub created_at: String,
    pub created_by: String,
    pub active: i64,
}

/// A server running-gag or member lore note.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LoreEntry {
    pub topic: String,
    pub note: String,
    pub updated_at: String,
    pub updated_by: String,
}

/// Repository for bot memory / statistics storage.
#[async_trait]
pub trait MemoryRepository: Send + Sync {
    /// Record a roast event.
    async fn record_roast(
        &self,
        triggerer_id: &str,
        target_id: Option<&str>,
        roast_type: &str,
    ) -> Result<(), DbError>;

    /// Return the last `limit` used news topics, most recent first.
    async fn recent_topics(&self, limit: usize) -> Result<Vec<String>, DbError>;

    /// Store a news topic to avoid repeating it.
    async fn remember_topic(&self, topic: &str) -> Result<(), DbError>;

    /// Get the global microsoft + quoi_feur counts.
    async fn get_stats(&self) -> Result<(i64, i64), DbError>;

    /// Increment the Microsoft roast counter.
    async fn increment_microsoft_count(&self) -> Result<(), DbError>;

    /// Increment the quoi-feur counter.
    async fn increment_quoi_feur_count(&self) -> Result<(), DbError>;

    /// Total count for a specific roast type.
    async fn get_roast_count(&self, roast_type: &str) -> Result<i64, DbError>;

    /// Top triggerers for a roast type.
    async fn get_top_triggerers(
        &self,
        roast_type: &str,
        limit: usize,
    ) -> Result<Vec<(String, i64)>, DbError>;

    /// Top targets for a roast type.
    async fn get_top_targets(
        &self,
        roast_type: &str,
        limit: usize,
    ) -> Result<Vec<(String, i64)>, DbError>;

    /// Description of a channel, if one is set.
    async fn get_channel_description(&self, channel_id: &str) -> Result<Option<String>, DbError>;

    /// Create or replace the description of a channel.
    async fn set_channel_description(
        &self,
        channel_id: &str,
        description: &str,
        updated_by: &str,
    ) -> Result<(), DbError>;

    /// Remove the description of a channel. True when there was one.
    async fn delete_channel_description(&self, channel_id: &str) -> Result<bool, DbError>;

    /// Every channel description, by channel id.
    async fn list_channel_descriptions(&self) -> Result<Vec<ChannelDescription>, DbError>;

    /// Store a sent roast with its context so reactions and follow-ups can be linked to it.
    async fn record_roast_history(&self, record: &RoastRecord) -> Result<(), DbError>;

    /// True if `bot_message_id` is a tracked roast in `roast_history`.
    async fn has_roast_history(&self, bot_message_id: &str) -> Result<bool, DbError>;

    /// Most recent tracked roast in `channel_id` created at or after `since_rfc3339`.
    async fn latest_roast_in_channel(
        &self,
        channel_id: &str,
        since_rfc3339: &str,
    ) -> Result<Option<String>, DbError>;

    /// Append a human follow-up line (e.g. reply or immediate reaction in chat) to a roast.
    async fn append_roast_followup(&self, bot_message_id: &str, line: &str) -> Result<(), DbError>;

    /// Insert or update a user's reaction score on a tracked roast.
    async fn upsert_feedback(
        &self,
        bot_message_id: &str,
        user_id: &str,
        emoji: &str,
        score: i64,
    ) -> Result<(), DbError>;

    /// Remove a user's reaction score from a tracked roast.
    async fn remove_feedback(
        &self,
        bot_message_id: &str,
        user_id: &str,
        emoji: &str,
    ) -> Result<(), DbError>;

    /// Aggregated feedback scores per humour register.
    async fn get_register_scores(&self) -> Result<Vec<RegisterScore>, DbError>;

    /// Best-rated roasts (net score > 0), highest score first.
    async fn get_top_roasts(&self, limit: usize) -> Result<Vec<RatedRoast>, DbError>;

    /// Worst-rated roasts (net score < 0), lowest score first.
    async fn get_worst_roasts(&self, limit: usize) -> Result<Vec<RatedRoast>, DbError>;

    /// Most recently rated roasts (having at least one feedback entry).
    async fn get_recent_rated_roasts(&self, limit: usize) -> Result<Vec<RatedRoast>, DbError>;

    /// Number of distinct roasts that received feedback after `since_rfc3339` (or ever if `None`).
    async fn count_rated_roasts_since(&self, since_rfc3339: Option<&str>) -> Result<i64, DbError>;

    /// Currently active learned prompt lessons, if any.
    async fn get_active_prompt_lessons(&self) -> Result<Option<PromptLesson>, DbError>;

    /// Save a new active version of learned prompt lessons.
    async fn save_prompt_lessons(
        &self,
        content: &str,
        summary: &str,
        source_count: i64,
        created_by: &str,
    ) -> Result<PromptLesson, DbError>;

    /// List prompt lesson versions, newest first.
    async fn list_prompt_lessons(&self, limit: usize) -> Result<Vec<PromptLesson>, DbError>;

    /// Roll back / activate a specific prompt lesson version. False if version does not exist.
    async fn activate_prompt_version(&self, version: i64) -> Result<bool, DbError>;

    /// Deactivate all learned prompt lessons (return to baseline prompt).
    async fn disable_prompt_lessons(&self) -> Result<(), DbError>;

    /// List every server lore / running-gag entry.
    async fn list_lore(&self) -> Result<Vec<LoreEntry>, DbError>;

    /// Insert or update a server lore entry.
    async fn set_lore(&self, topic: &str, note: &str, updated_by: &str) -> Result<(), DbError>;

    /// Delete a server lore entry. True if it existed.
    async fn delete_lore(&self, topic: &str) -> Result<bool, DbError>;
}
