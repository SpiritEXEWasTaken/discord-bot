pub mod community;
pub mod levels;
pub mod moderation;
pub mod ping;
pub mod tickets;

use crate::{Data, Error};

/// Every slash command the bot exposes. Add new command modules here.
pub fn all() -> Vec<poise::Command<Data, Error>> {
    use moderation as m;
    vec![
        ping::ping(),
        m::warn(),
        m::timeout(),
        m::kick(),
        m::ban(),
        m::tempban(),
        m::unban(),
        m::softban(),
        m::purge(),
        m::clear(),
        m::slowmode(),
        m::lock(),
        m::unlock(),
        m::nick(),
        m::case(),
        m::history(),
        m::lockdown_end(),
        tickets::ticket(),
        levels::rank(),
        levels::leaderboard(),
        m::report(),
        m::report_message(),
        community::giveaway(),
        community::poll(),
        community::remind(),
        community::reminders(),
        community::afk(),
        community::tag(),
        community::autoresponse(),
        community::announce(),
        community::help(),
        community::serverinfo(),
        community::userinfo(),
        community::avatar(),
        crate::lanternfall::lanternfall(),
    ]
}
