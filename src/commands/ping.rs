use crate::{Context, Error};

/// Checks that the bot is online.
#[poise::command(slash_command)]
pub async fn ping(ctx: Context<'_>) -> Result<(), Error> {
    let uptime = ctx.data().started.elapsed().as_secs();
    ctx.say(format!("Pong! Online for {uptime}s.")).await?;
    Ok(())
}
