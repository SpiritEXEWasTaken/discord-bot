-- New-video announcements. `youtube_state` marks a server as "baselined": the first look at the feed only records
-- the existing videos (no announcements), so an old back catalogue is never posted. `youtube_seen` holds the videos
-- already handled.
CREATE TABLE IF NOT EXISTS youtube_state (
    guild_id    INTEGER PRIMARY KEY,
    baselined_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS youtube_seen (
    guild_id INTEGER NOT NULL,
    video_id TEXT    NOT NULL,
    PRIMARY KEY (guild_id, video_id)
);
