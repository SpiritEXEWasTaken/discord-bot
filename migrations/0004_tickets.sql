-- Phase 5: tickets. A ticket is a private channel for one member and the staff, or a staff-only channel
-- opened from a report.
CREATE TABLE IF NOT EXISTS tickets (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL REFERENCES guilds (guild_id) ON DELETE CASCADE,
    channel_id INTEGER UNIQUE,                 -- NULL only for the moment between insert and channel create
    opener_id  INTEGER NOT NULL,
    subject    TEXT    NOT NULL,
    report_id  INTEGER,                        -- the report this ticket came from, if any
    status     TEXT    NOT NULL DEFAULT 'open', -- open, closed, deleted
    created_at TEXT    NOT NULL DEFAULT (datetime('now')),
    closed_at  TEXT
);

CREATE INDEX IF NOT EXISTS idx_tickets_guild_status ON tickets (guild_id, status);
