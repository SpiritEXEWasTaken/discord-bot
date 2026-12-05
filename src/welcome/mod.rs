//! Phase 6: welcome and goodbye messages, and auto-role on join. All of it is per server and off until set
//! (see CLI.md: welcome.*, goodbye.*, autorole.role).
//! Placeholders in messages: {user} (mention), {username} (display name), {server}, {membercount}.
//! Each message is an embed with the member's avatar as a small image.

use poise::serenity_prelude as serenity;
use serenity::{ChannelId, CreateEmbed, CreateMessage, GuildId, Http, Member, User};

use crate::security::settings;
use crate::{Data, Error};

pub const DEFAULT_WELCOME: &str = "Welcome {user} to {server}! You are member {membercount}.";
pub const DEFAULT_GOODBYE: &str = "{username} left {server}.";

/// Fills in the placeholders. `count` is None when the member count isn't known.
pub fn render(template: &str, user_id: u64, username: &str, server: &str, count: Option<u64>) -> String {
    let count_text = count.map(|c| c.to_string()).unwrap_or_else(|| "?".to_string());
    template
        .replace("{user}", &format!("<@{user_id}>"))
        .replace("{username}", username)
        .replace("{server}", server)
        .replace("{membercount}", &count_text)
}

async fn member_count(http: &Http, guild: GuildId) -> Option<u64> {
    guild.to_partial_guild_with_counts(http).await.ok().and_then(|g| g.approximate_member_count)
}

async fn server_name(http: &Http, guild: GuildId) -> String {
    guild.to_partial_guild(http).await.map(|g| g.name).unwrap_or_else(|_| "the server".to_string())
}

/// Gives the auto-role and posts the welcome message.
pub async fn on_join(ctx: &serenity::Context, data: &Data, member: &Member) -> Result<(), Error> {
    let guild = member.guild_id;
    if let Some(role) = settings::role(&data.db, guild, "autorole.role").await? {
        if let Err(e) = member.add_role(&ctx.http, role).await {
            tracing::warn!("could not give the auto-role: {e}");
        }
    }
    if !settings::flag(&data.db, guild, "welcome.enabled").await? {
        return Ok(());
    }
    let Some(channel) = settings::channel(&data.db, guild, "welcome.channel").await? else {
        return Ok(());
    };
    let template = settings::get(&data.db, guild, "welcome.message").await?.unwrap_or_else(|| DEFAULT_WELCOME.to_string());
    let server = server_name(&ctx.http, guild).await;
    let count = member_count(&ctx.http, guild).await;
    let text = render(&template, member.user.id.get(), member.display_name(), &server, count);
    post(ctx, channel, "👋 Welcome!", &text, 0x2ecc71, Some(member.user.face())).await;
    Ok(())
}

/// Posts the goodbye message when someone leaves. Uses the display name, since a mention wouldn't resolve.
pub async fn on_leave(ctx: &serenity::Context, data: &Data, guild: GuildId, user: &User) -> Result<(), Error> {
    if !settings::flag(&data.db, guild, "goodbye.enabled").await? {
        return Ok(());
    }
    let Some(channel) = settings::channel(&data.db, guild, "goodbye.channel").await? else {
        return Ok(());
    };
    let template = settings::get(&data.db, guild, "goodbye.message").await?.unwrap_or_else(|| DEFAULT_GOODBYE.to_string());
    let server = server_name(&ctx.http, guild).await;
    let count = member_count(&ctx.http, guild).await;
    let display = user.global_name.as_deref().unwrap_or(&user.name);
    let text = render(&template, user.id.get(), display, &server, count);
    post(ctx, channel, "👋 Goodbye", &text, 0x95a5a6, Some(user.face())).await;
    Ok(())
}

async fn post(ctx: &serenity::Context, channel: ChannelId, title: &str, text: &str, colour: u32, avatar: Option<String>) {
    let mut embed = CreateEmbed::new().title(title).description(text).colour(colour);
    if let Some(url) = avatar {
        embed = embed.thumbnail(url);
    }
    if let Err(e) = channel.send_message(&ctx.http, CreateMessage::new().embed(embed)).await {
        tracing::warn!("could not post a welcome or goodbye message: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_every_placeholder() {
        let out = render("Hi {user} ({username}) to {server}, member {membercount}!", 42, "sam", "Our Server", Some(120));
        assert_eq!(out, "Hi <@42> (sam) to Our Server, member 120!");
    }

    #[test]
    fn unknown_member_count_shows_a_question_mark() {
        assert_eq!(render("{membercount}", 1, "x", "s", None), "?");
    }

    #[test]
    fn leaves_plain_text_alone() {
        assert_eq!(render("no placeholders", 1, "x", "s", Some(3)), "no placeholders");
    }
}
