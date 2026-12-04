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
}
