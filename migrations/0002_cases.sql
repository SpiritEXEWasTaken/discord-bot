-- Phase 4: moderation cases. Every action gets a case number that is unique per guild.
CREATE TABLE IF NOT EXISTS cases (
    guild_id     INTEGER NOT NULL REFERENCES guilds (guild_id) ON DELETE CASCADE,
    case_no      INTEGER NOT NULL,
    kind         TEXT    NOT NULL,              -- warn, timeout, kick, ban, tempban, unban, softban, purge, slowmode, lock, unlock, nickname
    target_id    INTEGER NOT NULL,              -- the user acted on (0 for channel-only actions)
    moderator_id INTEGER NOT NULL,              -- who did it (0 for the bot itself)
    reason       TEXT    NOT NULL DEFAULT '',
    created_at   TEXT    NOT NULL DEFAULT (datetime('now')),
    expires_at   TEXT,                          -- set for timeouts and tempbans
    active       INTEGER NOT NULL DEFAULT 1,    -- 0 once a tempban or timeout has ended
    PRIMARY KEY (guild_id, case_no)
);

CREATE INDEX IF NOT EXISTS idx_cases_target ON cases (guild_id, target_id);

-- Edit history for case reasons, so an edit never silently rewrites the record.
CREATE TABLE IF NOT EXISTS case_edits (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL,
    case_no    INTEGER NOT NULL,
    editor_id  INTEGER NOT NULL,
    old_reason TEXT    NOT NULL,
    new_reason TEXT    NOT NULL,
    edited_at  TEXT    NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (guild_id, case_no) REFERENCES cases (guild_id, case_no) ON DELETE CASCADE
);
