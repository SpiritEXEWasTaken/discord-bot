-- Phase 4: user reports. Staff act on them from buttons in the reports channel.
CREATE TABLE IF NOT EXISTS reports (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id         INTEGER NOT NULL REFERENCES guilds (guild_id) ON DELETE CASCADE,
    reporter_id      INTEGER NOT NULL,
    target_user_id   INTEGER NOT NULL,
    channel_id       INTEGER,                   -- where the reported message was (NULL for a user report)
    message_id       INTEGER,
    reason           TEXT    NOT NULL,
    status           TEXT    NOT NULL DEFAULT 'open',   -- open, dismissed, warned, timed_out, banned, ticket
    staff_message_id INTEGER,                   -- the post in the reports channel
    created_at       TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_reports_guild_status ON reports (guild_id, status);
