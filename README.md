# Spirit.EXE

![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue)
![Language: Rust](https://img.shields.io/badge/made%20with-Rust-DEA584?logo=rust&logoColor=white)
![Platform: Linux](https://img.shields.io/badge/platform-Linux-FCC624?logo=linux&logoColor=black)
![AI-assisted](https://img.shields.io/badge/AI--assisted-Claude%20Code-D97757?logo=claude&logoColor=white)
![Last commit](https://img.shields.io/github/last-commit/SpiritEXEWasTaken/discord-bot)

> [!WARNING]
> **AI-assisted.** This project was written with an AI coding assistant and only lightly reviewed by a human.
> The bot can kick, ban, time out and delete messages, create and delete channels and roles, and read every message it can see.
> Read the code and try it on a test server first, before adding it to a server you care about.

An all-in-one, self-hostable Discord bot written in Rust: moderation, AutoMod, verification, tickets, leveling,
giveaways, polls and more. Everything is per-server and **off until you turn it on**. Single static binary, SQLite
database, no external services, AGPL-3.0 licensed.

## Features
- **Security:** honeypot channel, in-Discord verification (button + quick check, 3 tries), AutoMod (invites, mentions, caps, zalgo, banned words, flooding), raid lockdown, logs for messages, members and mod actions.
- **Moderation:** warn (3 strikes), timeout, kick, ban, tempban, softban, purge, `/clear`, slowmode, lock, nick, cases and history, reports.
- **Community:** tickets, welcome and goodbye, reaction-role menus, XP and levels with role rewards, starboard, sticky messages.
- **Fun and tools:** giveaways, polls, reminders, AFK, tags, auto-responses, scheduled announcements, YouTube new-video alerts, `/help`, `/serverinfo`, `/userinfo`, `/avatar`.
- **Admin CLI (`botctl`):** manage the server from a terminal over a local Unix socket. Nothing is exposed to the network. See [CLI.md](CLI.md).
- **Safe by design:** destructive actions need `--confirm`, `--dry-run` shows what would happen, daily database backups with rotation.
- **LanternFall stats:** a disabled stub, ready for a game API later.

## Quick start
Full steps are in [docs/SETUP.md](docs/SETUP.md). In short:
1. Create a bot in the Discord Developer Portal and turn on the **Message Content** and **Server Members** intents.
2. Copy `.env.example` to `.env` (put the token there, `chmod 600`) and `config.example.toml` to `config.toml`.
3. `cargo build --release`, then run `deploy/install-service.sh` to install the systemd service.
4. Configure it with `botctl config set <server> <key> <value>`.

## Development
`cargo test` runs the unit tests. `cargo deny check` checks dependency licences (AGPL-3.0-compatible only). See [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence
[AGPL-3.0](LICENSE). You can use, change and share it. If you run a modified version for other people (for example as a public bot), or distribute it, you must also publish your changes under AGPL-3.0.
