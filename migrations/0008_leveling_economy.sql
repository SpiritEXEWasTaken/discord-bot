-- Phase 7: XP and levels, coins, role rewards for levels, and a role shop. Everything is keyed by guild.
CREATE TABLE IF NOT EXISTS member_xp (
    guild_id INTEGER NOT NULL,
    user_id  INTEGER NOT NULL,
    xp       INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);

CREATE TABLE IF NOT EXISTS economy (
    guild_id   INTEGER NOT NULL,
    user_id    INTEGER NOT NULL,
    coins      INTEGER NOT NULL DEFAULT 0,
    last_daily INTEGER NOT NULL DEFAULT 0,   -- unix seconds of the last /daily claim
    PRIMARY KEY (guild_id, user_id)
);

CREATE TABLE IF NOT EXISTS xp_rewards (
    guild_id INTEGER NOT NULL,
    level    INTEGER NOT NULL,
    role_id  INTEGER NOT NULL,
    PRIMARY KEY (guild_id, level, role_id)
);

CREATE TABLE IF NOT EXISTS shop_items (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id INTEGER NOT NULL,
    name     TEXT    NOT NULL,
    price    INTEGER NOT NULL,
    role_id  INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_member_xp ON member_xp (guild_id, xp);
