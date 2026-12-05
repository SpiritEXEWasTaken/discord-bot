-- Sticky messages: the bot keeps one message at the bottom of a channel by deleting and reposting it.
CREATE TABLE IF NOT EXISTS sticky_messages (
    channel_id      INTEGER PRIMARY KEY,
    guild_id        INTEGER NOT NULL,
    content         TEXT NOT NULL,
    last_message_id INTEGER
);
