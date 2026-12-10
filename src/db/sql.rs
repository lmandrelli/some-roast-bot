use std::path::Path;

use async_trait::async_trait;
use chrono::Utc;
use sqlx::AnyPool;
use sqlx::any::AnyPoolOptions;
use sqlx::migrate::Migrator;

use crate::db::{
    ChannelDescription, LoreEntry, MemoryRepository, PromptLesson, RatedRoast, RegisterScore,
    RoastRecord,
};
use crate::error::DbError;

/// Cap stored follow-up reactions per roast so one chatty thread never bloats DB rows.
const MAX_FOLLOWUP_CHARS: usize = 600;
const MAX_FOLLOWUP_LINES: usize = 4;

static SQLITE_MIGRATOR: Migrator = sqlx::migrate!("./migrations/sqlite");
static POSTGRES_MIGRATOR: Migrator = sqlx::migrate!("./migrations/postgres");

/// Memory repository on SQLite or Postgres through the sqlx `Any` driver.
/// Queries are written once in the SQL subset both backends accept
/// (`$N` placeholders, `ON CONFLICT`, `CAST(... AS BIGINT)`).
pub struct SqlMemoryRepository {
    pool: AnyPool,
}

impl SqlMemoryRepository {
    /// Connect to `database_url` when set, otherwise to the SQLite file at
    /// `sqlite_path`, then apply the migrations of that backend.
    pub async fn connect(database_url: Option<&str>, sqlite_path: &Path) -> Result<Self, DbError> {
        sqlx::any::install_default_drivers();

        let url = match database_url {
            Some(url) => url.to_string(),
            None => {
                if let Some(parent) = sqlite_path.parent() {
                    std::fs::create_dir_all(parent).map_err(sqlx::Error::Io)?;
                }
                format!("sqlite://{}?mode=rwc", sqlite_path.display())
            }
        };

        let (backend, migrator, max_connections) = if url.starts_with("sqlite:") {
            ("sqlite", &SQLITE_MIGRATOR, 1)
        } else if url.starts_with("postgres:") || url.starts_with("postgresql:") {
            ("postgres", &POSTGRES_MIGRATOR, 5)
        } else {
            return Err(DbError(sqlx::Error::Configuration(
                "DATABASE_URL must start with postgres:// or sqlite:".into(),
            )));
        };

        let pool = AnyPoolOptions::new()
            .max_connections(max_connections)
            .connect(&url)
            .await?;
        migrator.run(&pool).await.map_err(sqlx::Error::from)?;

        match database_url {
            Some(_) => tracing::info!("Memory database initialised ({backend})"),
            None => tracing::info!("Memory database initialised at {}", sqlite_path.display()),
        }

        Ok(SqlMemoryRepository { pool })
    }
}

#[async_trait]
impl MemoryRepository for SqlMemoryRepository {
    async fn record_roast(
        &self,
        triggerer_id: &str,
        target_id: Option<&str>,
        roast_type: &str,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO roast_stats (triggerer_id, target_id, roast_type, count) VALUES ($1, $2, $3, 1)
             ON CONFLICT (triggerer_id, target_id, roast_type) DO UPDATE SET count = roast_stats.count + 1",
        )
        .bind(triggerer_id)
        .bind(target_id)
        .bind(roast_type)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn recent_topics(&self, limit: usize) -> Result<Vec<String>, DbError> {
        Ok(
            sqlx::query_scalar("SELECT topic FROM news ORDER BY id DESC LIMIT $1")
                .bind(limit as i64)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    async fn remember_topic(&self, topic: &str) -> Result<(), DbError> {
        sqlx::query("INSERT INTO news (topic, used_at) VALUES ($1, $2)")
            .bind(topic)
            .bind(Utc::now().to_rfc3339())
            .execute(&self.pool)
            .await?;
        // Keep only the 10 most recent topics to prevent prompt bloat
        sqlx::query(
            "DELETE FROM news WHERE id NOT IN (SELECT id FROM news ORDER BY id DESC LIMIT 10)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn get_stats(&self) -> Result<(i64, i64), DbError> {
        Ok(
            sqlx::query_as("SELECT microsoft, quoi_feur FROM stats WHERE id = 1")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    async fn increment_microsoft_count(&self) -> Result<(), DbError> {
        sqlx::query("UPDATE stats SET microsoft = microsoft + 1 WHERE id = 1")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn increment_quoi_feur_count(&self) -> Result<(), DbError> {
        sqlx::query("UPDATE stats SET quoi_feur = quoi_feur + 1 WHERE id = 1")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn get_roast_count(&self, roast_type: &str) -> Result<i64, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT CAST(COALESCE(SUM(count), 0) AS BIGINT) FROM roast_stats WHERE roast_type = $1",
        )
        .bind(roast_type)
        .fetch_one(&self.pool)
        .await?)
    }

    async fn get_top_triggerers(
        &self,
        roast_type: &str,
        limit: usize,
    ) -> Result<Vec<(String, i64)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT triggerer_id, CAST(SUM(count) AS BIGINT) AS total
             FROM roast_stats
             WHERE roast_type = $1
             GROUP BY triggerer_id
             ORDER BY total DESC
             LIMIT $2",
        )
        .bind(roast_type)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn get_top_targets(
        &self,
        roast_type: &str,
        limit: usize,
    ) -> Result<Vec<(String, i64)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT target_id, CAST(SUM(count) AS BIGINT) AS total
             FROM roast_stats
             WHERE roast_type = $1 AND target_id IS NOT NULL
             GROUP BY target_id
             ORDER BY total DESC
             LIMIT $2",
        )
        .bind(roast_type)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn get_channel_description(&self, channel_id: &str) -> Result<Option<String>, DbError> {
        Ok(
            sqlx::query_scalar(
                "SELECT description FROM channel_descriptions WHERE channel_id = $1",
            )
            .bind(channel_id)
            .fetch_optional(&self.pool)
            .await?,
        )
    }

    async fn set_channel_description(
        &self,
        channel_id: &str,
        description: &str,
        updated_by: &str,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO channel_descriptions (channel_id, description, updated_at, updated_by)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (channel_id) DO UPDATE SET
                 description = excluded.description,
                 updated_at = excluded.updated_at,
                 updated_by = excluded.updated_by",
        )
        .bind(channel_id)
        .bind(description)
        .bind(Utc::now().to_rfc3339())
        .bind(updated_by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete_channel_description(&self, channel_id: &str) -> Result<bool, DbError> {
        let result = sqlx::query("DELETE FROM channel_descriptions WHERE channel_id = $1")
            .bind(channel_id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    async fn list_channel_descriptions(&self) -> Result<Vec<ChannelDescription>, DbError> {
        Ok(sqlx::query_as(
            "SELECT channel_id, description, updated_at, updated_by
             FROM channel_descriptions
             ORDER BY channel_id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn record_roast_history(&self, record: &RoastRecord) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO roast_history (
                 bot_message_id, channel_id, trigger_message_id, triggerer_id,
                 agent_type, register, model_name, prompt_version,
                 transcript, trigger_text, target_analysis, response, created_at
             )
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
             ON CONFLICT (bot_message_id) DO NOTHING",
        )
        .bind(&record.bot_message_id)
        .bind(&record.channel_id)
        .bind(&record.trigger_message_id)
        .bind(&record.triggerer_id)
        .bind(&record.agent_type)
        .bind(&record.register)
        .bind(&record.model_name)
        .bind(record.prompt_version)
        .bind(&record.transcript)
        .bind(&record.trigger_text)
        .bind(&record.target_analysis)
        .bind(&record.response)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn has_roast_history(&self, bot_message_id: &str) -> Result<bool, DbError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT CAST(COUNT(*) AS BIGINT) FROM roast_history WHERE bot_message_id = $1",
        )
        .bind(bot_message_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(count > 0)
    }

    async fn latest_roast_in_channel(
        &self,
        channel_id: &str,
        since_rfc3339: &str,
    ) -> Result<Option<String>, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT bot_message_id
             FROM roast_history
             WHERE channel_id = $1 AND created_at >= $2
             ORDER BY created_at DESC
             LIMIT 1",
        )
        .bind(channel_id)
        .bind(since_rfc3339)
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn append_roast_followup(&self, bot_message_id: &str, line: &str) -> Result<(), DbError> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let existing: Option<Option<String>> = sqlx::query_scalar(
            "SELECT followup_context FROM roast_history WHERE bot_message_id = $1",
        )
        .bind(bot_message_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(existing) = existing else {
            return Ok(());
        };
        let current = existing.unwrap_or_default();
        if current.lines().count() >= MAX_FOLLOWUP_LINES
            || current.chars().count() >= MAX_FOLLOWUP_CHARS
        {
            return Ok(());
        }
        let mut updated = if current.is_empty() {
            trimmed.to_string()
        } else {
            format!("{current}\n{trimmed}")
        };
        if updated.chars().count() > MAX_FOLLOWUP_CHARS {
            updated = updated.chars().take(MAX_FOLLOWUP_CHARS).collect();
        }
        sqlx::query("UPDATE roast_history SET followup_context = $1 WHERE bot_message_id = $2")
            .bind(&updated)
            .bind(bot_message_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn upsert_feedback(
        &self,
        bot_message_id: &str,
        user_id: &str,
        emoji: &str,
        score: i64,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO roast_feedback (bot_message_id, user_id, emoji, score, updated_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (bot_message_id, user_id, emoji) DO UPDATE SET
                 score = excluded.score,
                 updated_at = excluded.updated_at",
        )
        .bind(bot_message_id)
        .bind(user_id)
        .bind(emoji)
        .bind(score)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn remove_feedback(
        &self,
        bot_message_id: &str,
        user_id: &str,
        emoji: &str,
    ) -> Result<(), DbError> {
        sqlx::query(
            "DELETE FROM roast_feedback
             WHERE bot_message_id = $1 AND user_id = $2 AND emoji = $3",
        )
        .bind(bot_message_id)
        .bind(user_id)
        .bind(emoji)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn get_register_scores(&self) -> Result<Vec<RegisterScore>, DbError> {
        Ok(sqlx::query_as(
            "SELECT
                 h.register,
                 CAST(COALESCE(SUM(f.net_score), 0) AS BIGINT) AS total_score,
                 CAST(COUNT(f.bot_message_id) AS BIGINT) AS rated_count,
                 CAST(COALESCE(SUM(CASE WHEN f.net_score > 0 THEN 1 ELSE 0 END), 0) AS BIGINT) AS positive_count,
                 CAST(COALESCE(SUM(CASE WHEN f.net_score < 0 THEN 1 ELSE 0 END), 0) AS BIGINT) AS negative_count
             FROM roast_history h
             INNER JOIN (
                 SELECT bot_message_id, CAST(SUM(score) AS BIGINT) AS net_score
                 FROM roast_feedback
                 GROUP BY bot_message_id
             ) f ON f.bot_message_id = h.bot_message_id
             WHERE h.register IS NOT NULL
             GROUP BY h.register
             ORDER BY total_score DESC, h.register ASC",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn get_top_roasts(&self, limit: usize) -> Result<Vec<RatedRoast>, DbError> {
        Ok(sqlx::query_as(
            "SELECT
                 h.bot_message_id, h.channel_id, h.agent_type, h.register, h.model_name,
                 h.prompt_version, h.transcript, h.trigger_text, h.target_analysis,
                 h.response, h.followup_context, h.created_at,
                 f.net_score, f.upvotes, f.downvotes
             FROM roast_history h
             INNER JOIN (
                 SELECT
                     bot_message_id,
                     CAST(SUM(score) AS BIGINT) AS net_score,
                     CAST(SUM(CASE WHEN score > 0 THEN 1 ELSE 0 END) AS BIGINT) AS upvotes,
                     CAST(SUM(CASE WHEN score < 0 THEN 1 ELSE 0 END) AS BIGINT) AS downvotes
                 FROM roast_feedback
                 GROUP BY bot_message_id
             ) f ON f.bot_message_id = h.bot_message_id
             WHERE f.net_score > 0
             ORDER BY f.net_score DESC, h.created_at DESC
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn get_worst_roasts(&self, limit: usize) -> Result<Vec<RatedRoast>, DbError> {
        Ok(sqlx::query_as(
            "SELECT
                 h.bot_message_id, h.channel_id, h.agent_type, h.register, h.model_name,
                 h.prompt_version, h.transcript, h.trigger_text, h.target_analysis,
                 h.response, h.followup_context, h.created_at,
                 f.net_score, f.upvotes, f.downvotes
             FROM roast_history h
             INNER JOIN (
                 SELECT
                     bot_message_id,
                     CAST(SUM(score) AS BIGINT) AS net_score,
                     CAST(SUM(CASE WHEN score > 0 THEN 1 ELSE 0 END) AS BIGINT) AS upvotes,
                     CAST(SUM(CASE WHEN score < 0 THEN 1 ELSE 0 END) AS BIGINT) AS downvotes
                 FROM roast_feedback
                 GROUP BY bot_message_id
             ) f ON f.bot_message_id = h.bot_message_id
             WHERE f.net_score < 0
             ORDER BY f.net_score ASC, h.created_at DESC
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn get_recent_rated_roasts(&self, limit: usize) -> Result<Vec<RatedRoast>, DbError> {
        Ok(sqlx::query_as(
            "SELECT
                 h.bot_message_id, h.channel_id, h.agent_type, h.register, h.model_name,
                 h.prompt_version, h.transcript, h.trigger_text, h.target_analysis,
                 h.response, h.followup_context, h.created_at,
                 f.net_score, f.upvotes, f.downvotes
             FROM roast_history h
             INNER JOIN (
                 SELECT
                     bot_message_id,
                     CAST(SUM(score) AS BIGINT) AS net_score,
                     CAST(SUM(CASE WHEN score > 0 THEN 1 ELSE 0 END) AS BIGINT) AS upvotes,
                     CAST(SUM(CASE WHEN score < 0 THEN 1 ELSE 0 END) AS BIGINT) AS downvotes,
                     MAX(updated_at) AS last_feedback_at
                 FROM roast_feedback
                 GROUP BY bot_message_id
             ) f ON f.bot_message_id = h.bot_message_id
             ORDER BY f.last_feedback_at DESC, h.created_at DESC
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn count_rated_roasts_since(&self, since_rfc3339: Option<&str>) -> Result<i64, DbError> {
        let count: i64 = match since_rfc3339 {
            Some(since) => {
                sqlx::query_scalar(
                    "SELECT CAST(COUNT(DISTINCT f.bot_message_id) AS BIGINT)
                     FROM roast_feedback f
                     INNER JOIN roast_history h ON h.bot_message_id = f.bot_message_id
                     WHERE f.updated_at > $1",
                )
                .bind(since)
                .fetch_one(&self.pool)
                .await?
            }
            None => {
                sqlx::query_scalar(
                    "SELECT CAST(COUNT(DISTINCT f.bot_message_id) AS BIGINT)
                     FROM roast_feedback f
                     INNER JOIN roast_history h ON h.bot_message_id = f.bot_message_id",
                )
                .fetch_one(&self.pool)
                .await?
            }
        };
        Ok(count)
    }

    async fn get_active_prompt_lessons(&self) -> Result<Option<PromptLesson>, DbError> {
        Ok(sqlx::query_as(
            "SELECT version, content, summary, source_count, created_at, created_by, active
             FROM prompt_lessons
             WHERE active = 1
             ORDER BY version DESC
             LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn save_prompt_lessons(
        &self,
        content: &str,
        summary: &str,
        source_count: i64,
        created_by: &str,
    ) -> Result<PromptLesson, DbError> {
        let next_version: i64 = sqlx::query_scalar(
            "SELECT CAST(COALESCE(MAX(version), 0) + 1 AS BIGINT) FROM prompt_lessons",
        )
        .fetch_one(&self.pool)
        .await?;
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE prompt_lessons SET active = 0 WHERE active = 1")
            .execute(&self.pool)
            .await?;
        sqlx::query(
            "INSERT INTO prompt_lessons (version, content, summary, source_count, created_at, created_by, active)
             VALUES ($1, $2, $3, $4, $5, $6, 1)",
        )
        .bind(next_version)
        .bind(content)
        .bind(summary)
        .bind(source_count)
        .bind(&now)
        .bind(created_by)
        .execute(&self.pool)
        .await?;
        Ok(PromptLesson {
            version: next_version,
            content: content.to_string(),
            summary: summary.to_string(),
            source_count,
            created_at: now,
            created_by: created_by.to_string(),
            active: 1,
        })
    }

    async fn list_prompt_lessons(&self, limit: usize) -> Result<Vec<PromptLesson>, DbError> {
        Ok(sqlx::query_as(
            "SELECT version, content, summary, source_count, created_at, created_by, active
             FROM prompt_lessons
             ORDER BY version DESC
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn activate_prompt_version(&self, version: i64) -> Result<bool, DbError> {
        let exists: i64 = sqlx::query_scalar(
            "SELECT CAST(COUNT(*) AS BIGINT) FROM prompt_lessons WHERE version = $1",
        )
        .bind(version)
        .fetch_one(&self.pool)
        .await?;
        if exists == 0 {
            return Ok(false);
        }
        sqlx::query("UPDATE prompt_lessons SET active = 0 WHERE active = 1")
            .execute(&self.pool)
            .await?;
        sqlx::query("UPDATE prompt_lessons SET active = 1 WHERE version = $1")
            .bind(version)
            .execute(&self.pool)
            .await?;
        Ok(true)
    }

    async fn disable_prompt_lessons(&self) -> Result<(), DbError> {
        sqlx::query("UPDATE prompt_lessons SET active = 0 WHERE active = 1")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list_lore(&self) -> Result<Vec<LoreEntry>, DbError> {
        Ok(sqlx::query_as(
            "SELECT topic, note, updated_at, updated_by
             FROM server_lore
             ORDER BY topic ASC",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn set_lore(&self, topic: &str, note: &str, updated_by: &str) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO server_lore (topic, note, updated_at, updated_by)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (topic) DO UPDATE SET
                 note = excluded.note,
                 updated_at = excluded.updated_at,
                 updated_by = excluded.updated_by",
        )
        .bind(topic)
        .bind(note)
        .bind(Utc::now().to_rfc3339())
        .bind(updated_by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete_lore(&self, topic: &str) -> Result<bool, DbError> {
        let result = sqlx::query("DELETE FROM server_lore WHERE topic = $1")
            .bind(topic)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique(prefix: &str) -> String {
        format!(
            "{prefix}-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        )
    }

    fn temp_sqlite_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("{}.sqlite", unique("some-roast-bot")))
    }

    /// Runs every repository operation. Keys are unique per run so the same
    /// Postgres database can be reused across runs.
    async fn exercise(repository: &SqlMemoryRepository) {
        let roast_type = unique("roast");
        assert_eq!(repository.get_roast_count(&roast_type).await.unwrap(), 0);
        for _ in 0..3 {
            repository
                .record_roast("alice", None, &roast_type)
                .await
                .unwrap();
        }
        for _ in 0..2 {
            repository
                .record_roast("bob", Some("alice"), &roast_type)
                .await
                .unwrap();
        }
        repository
            .record_roast("alice", Some("bob"), &roast_type)
            .await
            .unwrap();
        assert_eq!(repository.get_roast_count(&roast_type).await.unwrap(), 6);
        assert_eq!(
            repository.get_top_triggerers(&roast_type, 3).await.unwrap(),
            vec![("alice".to_string(), 4), ("bob".to_string(), 2)]
        );
        assert_eq!(
            repository.get_top_targets(&roast_type, 1).await.unwrap(),
            vec![("alice".to_string(), 2)]
        );

        let topics: Vec<String> = (0..12).map(|i| unique(&format!("topic{i}"))).collect();
        for topic in &topics {
            repository.remember_topic(topic).await.unwrap();
        }
        let expected: Vec<String> = topics.iter().rev().take(10).cloned().collect();
        assert_eq!(repository.recent_topics(20).await.unwrap(), expected);

        let (microsoft, quoi_feur) = repository.get_stats().await.unwrap();
        repository.increment_microsoft_count().await.unwrap();
        repository.increment_quoi_feur_count().await.unwrap();
        repository.increment_quoi_feur_count().await.unwrap();
        assert_eq!(
            repository.get_stats().await.unwrap(),
            (microsoft + 1, quoi_feur + 2)
        );

        let channel = unique("channel");
        assert_eq!(
            repository.get_channel_description(&channel).await.unwrap(),
            None
        );
        repository
            .set_channel_description(&channel, "memes", "alice")
            .await
            .unwrap();
        repository
            .set_channel_description(&channel, "memes sur l'IA", "bob")
            .await
            .unwrap();
        assert_eq!(
            repository.get_channel_description(&channel).await.unwrap(),
            Some("memes sur l'IA".to_string())
        );
        let listed = repository.list_channel_descriptions().await.unwrap();
        let row = listed.iter().find(|r| r.channel_id == channel).unwrap();
        assert_eq!(row.description, "memes sur l'IA");
        assert_eq!(row.updated_by, "bob");
        assert!(chrono::DateTime::parse_from_rfc3339(&row.updated_at).is_ok());
        assert!(
            repository
                .delete_channel_description(&channel)
                .await
                .unwrap()
        );
        assert!(
            !repository
                .delete_channel_description(&channel)
                .await
                .unwrap()
        );
        assert_eq!(
            repository.get_channel_description(&channel).await.unwrap(),
            None
        );

        // Roast history, feedback, register scores, prompt lessons, and lore.
        let msg_good = unique("msg-good");
        let msg_bad = unique("msg-bad");
        let ch = unique("chan");
        let before = (Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
        repository
            .record_roast_history(&RoastRecord {
                bot_message_id: msg_good.clone(),
                channel_id: ch.clone(),
                trigger_message_id: unique("trig"),
                triggerer_id: "u1".into(),
                agent_type: "channel".into(),
                register: Some("deadpan".into()),
                model_name: "test-model".into(),
                prompt_version: 0,
                transcript: "ctx good".into(),
                trigger_text: "roast alice".into(),
                target_analysis: Some("alice".into()),
                response: "banger".into(),
            })
            .await
            .unwrap();
        repository
            .record_roast_history(&RoastRecord {
                bot_message_id: msg_bad.clone(),
                channel_id: ch.clone(),
                trigger_message_id: unique("trig"),
                triggerer_id: "u2".into(),
                agent_type: "channel".into(),
                register: Some("absurd".into()),
                model_name: "test-model".into(),
                prompt_version: 0,
                transcript: "ctx bad".into(),
                trigger_text: "roast bob".into(),
                target_analysis: Some("bob".into()),
                response: "flop".into(),
            })
            .await
            .unwrap();

        assert!(repository.has_roast_history(&msg_good).await.unwrap());
        assert!(!repository.has_roast_history("missing-id").await.unwrap());
        assert_eq!(
            repository
                .latest_roast_in_channel(&ch, &before)
                .await
                .unwrap()
                .as_deref(),
            Some(msg_bad.as_str())
        );

        repository
            .append_roast_followup(&msg_bad, "u1: pas drôle")
            .await
            .unwrap();
        repository
            .upsert_feedback(&msg_good, "u1", "👍", 1)
            .await
            .unwrap();
        repository
            .upsert_feedback(&msg_good, "u2", "😂", 2)
            .await
            .unwrap();
        repository
            .upsert_feedback(&msg_bad, "u1", "👎", -1)
            .await
            .unwrap();

        let top = repository.get_top_roasts(5).await.unwrap();
        let good_row = top.iter().find(|r| r.bot_message_id == msg_good).unwrap();
        assert_eq!(good_row.net_score, 3);
        assert_eq!(good_row.upvotes, 2);

        let worst = repository.get_worst_roasts(5).await.unwrap();
        let bad_row = worst.iter().find(|r| r.bot_message_id == msg_bad).unwrap();
        assert_eq!(bad_row.net_score, -1);
        assert_eq!(bad_row.followup_context.as_deref(), Some("u1: pas drôle"));

        let reg_scores = repository.get_register_scores().await.unwrap();
        assert!(
            reg_scores
                .iter()
                .any(|s| s.register == "deadpan" && s.total_score >= 3)
        );
        assert!(
            reg_scores
                .iter()
                .any(|s| s.register == "absurd" && s.total_score <= -1)
        );

        assert!(repository.count_rated_roasts_since(None).await.unwrap() >= 2);
        repository
            .remove_feedback(&msg_bad, "u1", "👎")
            .await
            .unwrap();
        assert!(
            !repository
                .get_worst_roasts(5)
                .await
                .unwrap()
                .iter()
                .any(|r| r.bot_message_id == msg_bad)
        );

        let v1 = repository
            .save_prompt_lessons("- sois bref", "v1", 2, "coach")
            .await
            .unwrap();
        let v2 = repository
            .save_prompt_lessons("- sois bref\n- évite Casio", "v2", 4, "coach")
            .await
            .unwrap();
        assert_eq!(v2.version, v1.version + 1);
        assert_eq!(
            repository
                .get_active_prompt_lessons()
                .await
                .unwrap()
                .unwrap()
                .version,
            v2.version
        );
        assert!(
            repository
                .activate_prompt_version(v1.version)
                .await
                .unwrap()
        );
        assert_eq!(
            repository
                .get_active_prompt_lessons()
                .await
                .unwrap()
                .unwrap()
                .version,
            v1.version
        );
        assert!(!repository.activate_prompt_version(999_999).await.unwrap());
        repository.disable_prompt_lessons().await.unwrap();
        assert!(
            repository
                .get_active_prompt_lessons()
                .await
                .unwrap()
                .is_none()
        );

        let topic = unique("lore-topic");
        repository
            .set_lore(&topic, "fan de DeepSeek", "u1")
            .await
            .unwrap();
        assert!(
            repository
                .list_lore()
                .await
                .unwrap()
                .iter()
                .any(|l| l.topic == topic && l.note == "fan de DeepSeek")
        );
        assert!(repository.delete_lore(&topic).await.unwrap());
        assert!(!repository.delete_lore(&topic).await.unwrap());
    }

    const GENERAL: &str = "1405856652166565939";
    const MODERATOR_ONLY: &str = "1451620015991427117";

    #[tokio::test]
    async fn sqlite_seeds_channel_descriptions() {
        let path = temp_sqlite_path();
        let repository = SqlMemoryRepository::connect(None, &path).await.unwrap();
        let listed = repository.list_channel_descriptions().await.unwrap();
        assert_eq!(listed.len(), 18);
        assert!(listed.iter().all(|r| r.updated_by == "seed"));
        assert!(
            repository
                .get_channel_description(GENERAL)
                .await
                .unwrap()
                .unwrap()
                .contains("tout et n'importe quoi")
        );
        assert_eq!(
            repository
                .get_channel_description(MODERATOR_ONLY)
                .await
                .unwrap(),
            None
        );
    }

    /// The seed runs once: edits and deletions survive a restart.
    #[tokio::test]
    async fn sqlite_seed_keeps_edits_across_restarts() {
        let path = temp_sqlite_path();
        let repository = SqlMemoryRepository::connect(None, &path).await.unwrap();
        repository
            .set_channel_description(GENERAL, "edited", "42")
            .await
            .unwrap();
        assert!(
            repository
                .delete_channel_description("1405856652166565940")
                .await
                .unwrap()
        );
        repository.pool.close().await;

        let repository = SqlMemoryRepository::connect(None, &path).await.unwrap();
        assert_eq!(
            repository.get_channel_description(GENERAL).await.unwrap(),
            Some("edited".to_string())
        );
        assert_eq!(
            repository
                .get_channel_description("1405856652166565940")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            repository.list_channel_descriptions().await.unwrap().len(),
            17
        );
    }

    /// The seed statement itself does not overwrite an existing row.
    #[tokio::test]
    async fn sqlite_seed_statement_is_idempotent() {
        let path = temp_sqlite_path();
        let repository = SqlMemoryRepository::connect(None, &path).await.unwrap();
        repository
            .set_channel_description(GENERAL, "edited", "42")
            .await
            .unwrap();
        sqlx::raw_sql(include_str!(
            "../../migrations/sqlite/0003_channel_descriptions.sql"
        ))
        .execute(&repository.pool)
        .await
        .unwrap();
        assert_eq!(
            repository.get_channel_description(GENERAL).await.unwrap(),
            Some("edited".to_string())
        );
        assert_eq!(
            repository.list_channel_descriptions().await.unwrap().len(),
            18
        );
    }

    #[tokio::test]
    async fn sqlite_backend() {
        let path = temp_sqlite_path();
        let repository = SqlMemoryRepository::connect(None, &path).await.unwrap();
        exercise(&repository).await;
    }

    #[tokio::test]
    async fn sqlite_keeps_a_database_created_before_migrations() {
        let path = temp_sqlite_path();
        sqlx::any::install_default_drivers();
        let pool = AnyPool::connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../../migrations/sqlite/0001_init.sql"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE stats SET microsoft = 5 WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let repository = SqlMemoryRepository::connect(None, &path).await.unwrap();
        assert_eq!(repository.get_stats().await.unwrap(), (5, 0));
    }

    /// Set `TEST_DATABASE_URL=postgres://...` to run against Postgres.
    #[tokio::test]
    async fn postgres_backend() {
        let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
            eprintln!("TEST_DATABASE_URL not set, skipping");
            return;
        };
        let repository = SqlMemoryRepository::connect(Some(&url), Path::new(""))
            .await
            .unwrap();
        exercise(&repository).await;
    }
}
