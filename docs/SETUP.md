# Setup guide

Tested on Debian 13. Any Linux with systemd works.

## 1. Create the bot
1. Discord Developer Portal -> New Application -> Bot. Copy the token (you can reset it later; never share it).
2. Under **Privileged Gateway Intents** turn on **Server Members Intent** and **Message Content Intent**.
   The reactions intent (starboard) is not privileged.
3. Invite it with the `bot` and `applications.commands` scopes. It needs: Manage Roles, Manage Channels, Kick, Ban,
   Moderate Members, Manage Messages, Send Messages, Embed Links, Read Message History, Add Reactions. Put the bot's
   role **above** the roles it should manage.

## 2. Build
`cargo build --release` gives `target/release/discord-bot` and `target/release/botctl`. For a binary that runs on older
systems, build for `x86_64-unknown-linux-musl` (for example with `cargo-zigbuild`).

## 3. Configure
- `cp .env.example .env`, put `DISCORD_TOKEN=...` in it, `chmod 600 .env`.
- `cp config.example.toml config.toml`. Set `[bot] guild_id` while testing (commands appear instantly; without it they
  are global and can take up to an hour). `[backup]` sets where daily backups go and how many are kept (default 7).

## 4. Install as a service
`sudo deploy/install-service.sh <path-to-bot-binary> <source-dir> <your-user>` creates the `discord-bot` user, installs
to `/opt/discord-bot`, and starts the service. The admin socket is `/run/discord-bot/admin.sock`. Add yourself to the
`discord-bot` group to use `botctl` (log in again afterwards).

## 5. Turn features on
Everything is off until configured. Examples (IDs are Discord snowflakes; enable Developer Mode to copy them):
```
botctl config set <server> modlog.channel <channel>
botctl config set <server> xp.enabled true
botctl config set <server> xp.ignore_channels <channel>,<channel>
botctl config set <server> starboard.channel <channel>
botctl config set <server> starboard.threshold 2
botctl verify post <server>
```
All keys are in [CLI.md](../CLI.md). Sticky messages: `botctl sticky set <server> <channel> <text>`.

## 6. Backups and updates
- Daily backups are written to `data/backups/bot-YYYYMMDD.sqlite` (newest 7 kept). Copy them off the machine too.
- To update: build the new binary, run `install-service.sh` again. Your database and settings are kept; the
  database upgrades itself on start.
