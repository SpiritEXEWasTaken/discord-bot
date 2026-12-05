-- Phase 8: giveaways, polls, reminders, AFK, tags, auto-responses, scheduled announcements, starboard.
CREATE TABLE IF NOT EXISTS giveaways (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id      INTEGER NOT NULL,
    channel_id    INTEGER NOT NULL,
    message_id    INTEGER,
    prize         TEXT    NOT NULL,
    winners       INTEGER NOT NULL,
    required_role INTEGER,
    host_id       INTEGER NOT NULL,
    ends_at       INTEGER NOT NULL,
    ended         INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS giveaway_entries (
    giveaway_id INTEGER NOT NULL,
    user_id     INTEGER NOT NULL,
    PRIMARY KEY (giveaway_id, user_id)
);
CREATE TABLE IF NOT EXISTS polls (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL,
    channel_id INTEGER NOT NULL,
    message_id INTEGER,
    question   TEXT    NOT NULL,
    options    TEXT    NOT NULL,          -- one option per line
    ends_at    INTEGER,                   -- NULL = until ended by hand
    ended      INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS poll_votes (
    poll_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    choice  INTEGER NOT NULL,
    PRIMARY KEY (poll_id, user_id)
);
CREATE TABLE IF NOT EXISTS reminders (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL,
    channel_id INTEGER NOT NULL,
    text       TEXT    NOT NULL,
    due_at     INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS afk (
    guild_id INTEGER NOT NULL,
    user_id  INTEGER NOT NULL,
    reason   TEXT    NOT NULL,
    since    INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS tags (
    guild_id INTEGER NOT NULL,
    name     TEXT    NOT NULL,
    content  TEXT    NOT NULL,
    PRIMARY KEY (guild_id, name)
);
CREATE TABLE IF NOT EXISTS autoresponses (
    guild_id INTEGER NOT NULL,
    trigger  TEXT    NOT NULL,
    response TEXT    NOT NULL,
    PRIMARY KEY (guild_id, trigger)
);
CREATE TABLE IF NOT EXISTS announcements (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id    INTEGER NOT NULL,
    channel_id  INTEGER NOT NULL,
    content     TEXT    NOT NULL,
    next_at     INTEGER NOT NULL,
    repeat_secs INTEGER                   -- NULL = once
);
CREATE TABLE IF NOT EXISTS starboard (
    guild_id          INTEGER NOT NULL,
    source_message_id INTEGER NOT NULL,
    board_message_id  INTEGER NOT NULL,   -- 0 while the first post is being made
    stars             INTEGER NOT NULL,
    PRIMARY KEY (guild_id, source_message_id)
);
