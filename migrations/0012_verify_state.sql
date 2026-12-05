-- Verification state that must survive restarts.
-- Wrong answers per member (reset on success or after the staff alert).
CREATE TABLE IF NOT EXISTS verify_attempts (
    guild_id INTEGER NOT NULL,
    user_id  INTEGER NOT NULL,
    failures INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
-- Members who joined and have not verified yet, for the optional auto-kick (`verify.kick_after_hours`).
CREATE TABLE IF NOT EXISTS verify_pending (
    guild_id  INTEGER NOT NULL,
    user_id   INTEGER NOT NULL,
    joined_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id)
);
