-- Every message from a member is stored here, so a deleted message can still be shown in the log.
-- deleted/deleted_at are set when it's deleted. log_message_id is the log embed for it (NULL once removed).
CREATE TABLE IF NOT EXISTS messages (
    message_id     INTEGER PRIMARY KEY,
    guild_id       INTEGER NOT NULL,
    channel_id     INTEGER NOT NULL,
    author_id      INTEGER NOT NULL,
    author_name    TEXT    NOT NULL,
    content        TEXT    NOT NULL DEFAULT '',
    created_at     TEXT    NOT NULL DEFAULT (datetime('now')),
    edited_at      TEXT,
    deleted        INTEGER NOT NULL DEFAULT 0,
    deleted_at     TEXT,
    log_message_id INTEGER,
    log_removed    INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_messages_guild_channel ON messages (guild_id, channel_id);
CREATE INDEX IF NOT EXISTS idx_messages_log ON messages (log_message_id);
