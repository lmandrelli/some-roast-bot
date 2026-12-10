-- Roast history, reaction feedback, evolved prompt lessons, and server lore.
-- Timestamps stay RFC 3339 TEXT and booleans stay BIGINT (0/1) for sqlx Any
-- driver portability between SQLite and Postgres.

CREATE TABLE roast_history (
    bot_message_id     TEXT   PRIMARY KEY,
    channel_id         TEXT   NOT NULL,
    trigger_message_id TEXT   NOT NULL,
    triggerer_id       TEXT   NOT NULL,
    agent_type         TEXT   NOT NULL,
    register           TEXT,
    model_name         TEXT   NOT NULL,
    prompt_version     BIGINT NOT NULL DEFAULT 0,
    transcript         TEXT   NOT NULL,
    trigger_text       TEXT   NOT NULL,
    target_analysis    TEXT,
    response           TEXT   NOT NULL,
    followup_context   TEXT,
    created_at         TEXT   NOT NULL
);

CREATE INDEX idx_roast_history_channel_created
    ON roast_history (channel_id, created_at DESC);

CREATE TABLE roast_feedback (
    bot_message_id TEXT   NOT NULL,
    user_id        TEXT   NOT NULL,
    emoji          TEXT   NOT NULL,
    score          BIGINT NOT NULL,
    updated_at     TEXT   NOT NULL,
    PRIMARY KEY (bot_message_id, user_id, emoji)
);

CREATE INDEX idx_roast_feedback_message
    ON roast_feedback (bot_message_id);

CREATE TABLE prompt_lessons (
    version      BIGINT PRIMARY KEY,
    content      TEXT   NOT NULL,
    summary      TEXT   NOT NULL,
    source_count BIGINT NOT NULL DEFAULT 0,
    created_at   TEXT   NOT NULL,
    created_by   TEXT   NOT NULL,
    active       BIGINT NOT NULL DEFAULT 1
);

CREATE TABLE server_lore (
    topic      TEXT PRIMARY KEY,
    note       TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    updated_by TEXT NOT NULL
);
