//! New-video announcements from a YouTube channel's public feed (no API key). Every 10 minutes the bot reads
//! the feed and posts any video it hasn't seen, pinging a role. Settings (`botctl config set`):
//! `youtube.id` (the YouTube channel ID, `UC...`; off if unset), `youtube.channel` (Discord channel to post in),
//! `youtube.role` (role to ping, optional), `youtube.name` (name shown in the message, default: the YouTube
//! channel's name), `youtube.message` (optional text with `{channel}`, `{title}`, `{url}`).
//! The first look at a feed only records the existing videos, so nothing old is announced.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateAllowedMentions, CreateMessage, Http, RoleId};
use sqlx::SqlitePool;

use crate::community::rules::now;
use crate::security::settings;

pub const DEFAULT_MESSAGE: &str = "📺 **{channel}** posted a new video! **'{title}'**\n{url}";
const POLL_EVERY: Duration = Duration::from_secs(600);
/// If more than this many new videos show up at once, only the newest are announced.
const MAX_ANNOUNCE: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Video {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Feed {
    /// The channel's name.
    pub author: String,
    /// Newest first, as YouTube lists them.
    pub videos: Vec<Video>,
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = s.find(open)? + open.len();
    let end = s[start..].find(close)? + start;
    Some(&s[start..end])
}

/// Decodes the XML entities YouTube uses in titles.
pub fn unescape(s: &str) -> String {
    let mut out = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'");
    out = out.replace("&amp;", "&");
    out
}

/// Reads the Atom feed text. Entries without an ID are skipped.
pub fn parse_feed(xml: &str) -> Feed {
    let mut parts = xml.split("<entry>");
    let head = parts.next().unwrap_or("");
    let author = between(head, "<author>", "</author>").and_then(|a| between(a, "<name>", "</name>")).map(unescape).unwrap_or_default();
    let videos = parts
        .filter_map(|e| {
            let id = between(e, "<yt:videoId>", "</yt:videoId>")?.trim().to_string();
            let title = between(e, "<title>", "</title>").map(unescape).unwrap_or_default();
            (!id.is_empty()).then_some(Video { id, title: title.trim().to_string() })
        })
        .collect();
    Feed { author, videos }
}

/// A YouTube channel ID: `UC` plus 22 letters, digits, `-` or `_`.
pub fn is_valid_channel_id(s: &str) -> bool {
    s.len() == 24 && s.starts_with("UC") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn video_url(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

pub fn render(template: &str, channel: &str, title: &str, id: &str) -> String {
    template.replace("{channel}", channel).replace("{title}", title).replace("{url}", &video_url(id))
}

/// The videos to announce, oldest first: those not seen yet, at most `max` (the newest ones).
pub fn pick_new(videos: &[Video], seen: &HashSet<String>, max: usize) -> Vec<Video> {
    let mut fresh: Vec<Video> = videos.iter().filter(|v| !seen.contains(&v.id)).cloned().collect();
    fresh.truncate(max);
    fresh.reverse();
    fresh
}

async fn poll_guild(http: &Http, db: &SqlitePool, client: &reqwest::Client, guild: i64) -> Result<(), crate::Error> {
    let g = serenity::GuildId::new(guild as u64);
    let Some(yt_id) = settings::get(db, g, "youtube.id").await? else {
        return Ok(());
    };
    let yt_id = yt_id.trim().to_string();
    if !is_valid_channel_id(&yt_id) {
        return Err(format!("youtube.id `{yt_id}` is not a channel ID (it starts with UC)").into());
    }
    let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={yt_id}");
    let xml = client.get(url).send().await?.error_for_status()?.text().await?;
    let feed = parse_feed(&xml);

    let baselined: Option<(i64,)> = sqlx::query_as("SELECT baselined_at FROM youtube_state WHERE guild_id = ?").bind(guild).fetch_optional(db).await?;
    if baselined.is_none() {
        for v in &feed.videos {
            sqlx::query("INSERT OR IGNORE INTO youtube_seen (guild_id, video_id) VALUES (?, ?)").bind(guild).bind(&v.id).execute(db).await?;
        }
        sqlx::query("INSERT OR IGNORE INTO youtube_state (guild_id, baselined_at) VALUES (?, ?)").bind(guild).bind(now()).execute(db).await?;
        tracing::info!("youtube: recorded {} existing video(s) for guild {guild}, nothing announced", feed.videos.len());
        return Ok(());
    }

    let seen: HashSet<String> = sqlx::query_scalar::<_, String>("SELECT video_id FROM youtube_seen WHERE guild_id = ?").bind(guild).fetch_all(db).await?.into_iter().collect();
    let to_post = pick_new(&feed.videos, &seen, MAX_ANNOUNCE);
    // Mark everything new as handled first: better to miss a post than to post the same video twice.
    for v in feed.videos.iter().filter(|v| !seen.contains(&v.id)) {
        sqlx::query("INSERT OR IGNORE INTO youtube_seen (guild_id, video_id) VALUES (?, ?)").bind(guild).bind(&v.id).execute(db).await?;
    }
    if to_post.is_empty() {
        return Ok(());
    }
    let Some(channel) = settings::channel(db, g, "youtube.channel").await? else {
        return Err("youtube.channel (where to post) is not set".into());
    };
    let role: Option<RoleId> = settings::role(db, g, "youtube.role").await?;
    let template = settings::get(db, g, "youtube.message").await?.unwrap_or_else(|| DEFAULT_MESSAGE.to_string());
    let name = settings::get(db, g, "youtube.name").await?.filter(|n| !n.trim().is_empty()).unwrap_or(feed.author.clone());
    for v in to_post {
        let mut text = render(&template, &name, &v.title, &v.id);
        let mut mentions = CreateAllowedMentions::new();
        if let Some(r) = role {
            text = format!("<@&{}> {text}", r.get());
            mentions = mentions.roles(vec![r]);
        }
        let channel: ChannelId = channel;
        channel.send_message(http, CreateMessage::new().content(text).allowed_mentions(mentions)).await?;
    }
    Ok(())
}

async fn poll_all(http: &Http, db: &SqlitePool, client: &reqwest::Client) {
    let guilds: Vec<(i64,)> = match sqlx::query_as("SELECT DISTINCT guild_id FROM guild_settings WHERE key = 'youtube.id'").fetch_all(db).await {
        Ok(g) => g,
        Err(e) => {
            tracing::warn!("youtube: could not read settings: {e}");
            return;
        }
    };
    for (g,) in guilds {
        if let Err(e) = poll_guild(http, db, client, g).await {
            tracing::warn!("youtube check failed for guild {g}: {e}");
        }
    }
}

pub fn spawn(http: Arc<Http>, db: SqlitePool) {
    tokio::spawn(async move {
        let client = match reqwest::Client::builder()
            .user_agent("Spirit.EXE-discord-bot (+https://github.com/SpiritEXEWasTaken/discord-bot)")
            .timeout(Duration::from_secs(20))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("youtube: could not start the web client: {e}");
                return;
            }
        };
        let mut tick = tokio::time::interval(POLL_EVERY);
        loop {
            tick.tick().await;
            poll_all(&http, &db, &client).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns="http://www.w3.org/2005/Atom">
 <title>Spirit EXE</title>
 <author><name>Spirit EXE</name><uri>https://www.youtube.com/channel/UCyflSbMuy29_OKjzrnV0Rog</uri></author>
 <entry><id>yt:video:BBBB</id><yt:videoId>BBBB</yt:videoId><title>Tom &amp; Jerry &quot;live&quot; &lt;3</title><published>2026-12-02T10:00:00+00:00</published></entry>
 <entry><id>yt:video:AAAA</id><yt:videoId>AAAA</yt:videoId><title>First video</title></entry>
</feed>"#;

    #[test]
    fn feed_is_parsed_with_entities() {
        let f = parse_feed(XML);
        assert_eq!(f.author, "Spirit EXE");
        assert_eq!(f.videos.len(), 2);
        assert_eq!(f.videos[0], Video { id: "BBBB".into(), title: "Tom & Jerry \"live\" <3".into() });
        assert_eq!(f.videos[1].title, "First video");
    }

    #[test]
    fn an_empty_feed_has_no_videos() {
        let f = parse_feed("<feed><author><name>X</name></author></feed>");
        assert_eq!(f.author, "X");
        assert!(f.videos.is_empty());
    }

    #[test]
    fn only_unseen_videos_are_announced_oldest_first_and_capped() {
        let v = |id: &str| Video { id: id.into(), title: id.into() };
        let feed = vec![v("d"), v("c"), v("b"), v("a")]; // newest first
        let seen: HashSet<String> = ["a".to_string()].into();
        let ids: Vec<_> = pick_new(&feed, &seen, 10).into_iter().map(|x| x.id).collect();
        assert_eq!(ids, vec!["b", "c", "d"]);
        let capped: Vec<_> = pick_new(&feed, &seen, 2).into_iter().map(|x| x.id).collect();
        assert_eq!(capped, vec!["c", "d"]); // the newest two, oldest first
        assert!(pick_new(&feed, &feed.iter().map(|x| x.id.clone()).collect(), 3).is_empty());
    }

    #[test]
    fn channel_ids_are_checked() {
        assert!(is_valid_channel_id("UCyflSbMuy29_OKjzrnV0Rog"));
        assert!(!is_valid_channel_id("yflSbMuy29_OKjzrnV0Rog"));
        assert!(!is_valid_channel_id("UCshort"));
        assert!(!is_valid_channel_id("UCyflSbMuy29_OKjzrnV0R!g"));
    }

    #[test]
    fn message_is_filled_in() {
        let m = render(DEFAULT_MESSAGE, "Spirit.EXE", "My video", "XYZ");
        assert_eq!(m, "📺 **Spirit.EXE** posted a new video! **'My video'**\nhttps://www.youtube.com/watch?v=XYZ");
    }
}
