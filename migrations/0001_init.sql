-- Phase 1: per-guild base tables. Every feature stores its data keyed by guild_id.
CREATE TABLE IF NOT EXISTS guilds (
    guild_id   INTEGER PRIMARY KEY,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Generic per-guild key/value settings (module toggles, channel IDs, etc.).
CREATE TABLE IF NOT EXISTS guild_settings (
    guild_id INTEGER NOT NULL REFERENCES guilds (guild_id) ON DELETE CASCADE,
    key      TEXT    NOT NULL,
    value    TEXT    NOT NULL,
    PRIMARY KEY (guild_id, key)
);
