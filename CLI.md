# botctl reference

`botctl` is the admin CLI. It sends one request to the running bot over a local Unix socket.
Nothing is exposed to the network.

## Setup
- Socket: `--socket PATH`, or `$BOTCTL_SOCKET`. Default `data/admin.sock` (dev). The service uses `/run/discord-bot/admin.sock`.
- The bot must be running. Otherwise botctl reports "cannot reach the bot".
- Service access: your user must be in the `discord-bot` group (`usermod -aG discord-bot <user>`, then log in again).

## Flags
| Flag | Meaning |
|---|---|
| `--dry-run` | Show what would happen; change nothing. |
| `--confirm` | Required for deletes. |
| `--json` | Print the raw response. |
| `--kind text\|voice\|category` | Channel type for `channels create` (default text). |
| `--category <id>` | Parent category for `channels create`. |

IDs are Discord snowflakes (numbers). Enable Developer Mode in Discord to copy them.

## Commands
| Command | What it does | Destructive |
|---|---|---|
| `status` | Bot name and uptime | no |
| `channels list <guild>` | Channels: id, name, kind | no |
| `channels create <guild> <name> [--kind] [--category]` | Create a channel | no |
| `channels delete <channel> [--confirm]` | Delete a channel | **yes** |
| `roles list <guild>` | Roles: id, name | no |
| `roles create <guild> <name>` | Create a role | no |
| `roles delete <guild> <role> [--confirm]` | Delete a role | **yes** |
| `roles edit <guild> <role> [--allow P,..] [--deny P,..]` | Add or remove named permissions on a role. Other bits are kept. | no |
| `roles position <guild> <order>` | Set the whole role order in one request. `<order>` is comma-separated role IDs, top to bottom, and must list every role except @everyone exactly once. | no |
| `members give-role <guild> <user> <role>` | Give a member a role | no |
| `members take-role <guild> <user> <role>` | Remove a role from a member | no |
| `message send <channel> <text...>` | Post a plain-text message (max 2000 chars) | no |
| `config get <guild> <key>` | Read a per-server setting | no |
| `config set <guild> <key> <value...>` | Write a per-server setting (max 1000 chars) | no |
| `mod clear <guild> <channel> <all\|1h\|24h\|7d\|..>` | Delete every message in the timeframe, keeping pinned ones. `--dry-run` counts only. Needs `--confirm`. Messages over 14 days old are deleted one by one (slow). Max 10,000 scanned. | **yes** |
| `sticky set <guild> <channel> <text...>` | Keep a message at the bottom of a channel: after someone posts, the bot waits 2 s, deletes its old copy and reposts it. Mentions in it never ping. | no |
| `sticky remove <channel>` / `sticky list <guild>` | Remove a sticky (deletes its last copy) / list them | no |
| `message delete <channel> <message>` | Delete one message (needs `--confirm`) | **yes** |
| `logs [lines]` | Last N lines of the newest log (max 500) | no |

Keys use `a-z`, `0-9`, `_` and `.`, up to 64 characters (for example `welcome.enabled`).

## Examples
```
botctl status
botctl channels list 123456789012345678
botctl --dry-run channels create 123456789012345678 announcements
botctl channels delete 123456789012345678 --confirm
botctl config set 123456789012345678 welcome.enabled true
botctl --socket /run/discord-bot/admin.sock logs 20
```

## Safety
- Every request is logged by command name only (message text and arguments are not logged).
- Deletes refuse to run without `--confirm`.
- Mass actions (many channels or roles at once) are not built in. Ask first.

## Per-server settings (Phase 3)
Set with `botctl config set <guild> <key> <value>`. Everything is off until you turn it on.
Channel and role values are IDs. Lists are comma-separated IDs.

| Key | Value | Purpose |
|---|---|---|
| `modlog.channel` | channel ID | Shared mod log: honeypot, AutoMod, verification alerts |
| `log.messages` | channel ID | Message edits and deletes |
| `log.members` | channel ID | Joins and leaves |
| `honeypot.enabled` | `true` / `false` | Turn the honeypot on |
| `honeypot.channel` | channel ID | The honeypot channel |
| `honeypot.action` | `kick` (default), `ban`, `timeout` | What happens to someone who posts there |
| `honeypot.exempt_roles` | role IDs | Never affected (moderators are always exempt) |
| `automod.enabled` | `true` / `false` | Turn AutoMod on |
| `automod.invites` | `true` / `false` (default on) | Block invite links |
| `automod.mentions` | `true` / `false` (default on) | Block too many mentions |
| `automod.max_mentions` | number (default 5) | Mentions allowed per message |
| `automod.caps` | `true` / `false` (default on) | Block mostly-caps messages |
| `automod.zalgo` | `true` / `false` (default on) | Block zalgo text |
| `automod.words` | `true` / `false` (default on) | Block words from data/banned_words.txt |
| `automod.spam` | `true` / `false` (default on) | Block flooding and duplicate messages |
| `automod.exempt_roles` | role IDs | AutoMod does not apply to these roles |
| `automod.exempt_channels` | channel IDs | AutoMod does not apply in these channels |
| `verify.enabled` | `true` / `false` | Turn verification on |
| `verify.channel` | channel ID | Where `botctl verify post` puts the panel |
| `verify.role` | role ID | Given after passing the check |
| `verify.unverified_role` | role ID | Given to new members until they pass |
| `verify.kick_after_hours` | hours (1+; unset or 0 = off) | Kick members who still have the unverified role this long after joining. They get a DM and a case, and can rejoin. Members verified by staff or who left are skipped. Members already unverified when the bot starts are tracked from their real join time. |

Post the verification panel with `botctl verify post <guild>`.
The banned-word list is `data/banned_words.txt`, one word per line. Restart the bot after editing it.

## Raid protection (off until `raid.enabled` is true)
| Key | Value | Default | Purpose |
|---|---|---|---|
| `raid.enabled` | `true` / `false` | off | Turn raid protection on |
| `raid.join_threshold` | number | 10 | Joins that start a lockdown |
| `raid.window_secs` | seconds | 30 | Window the joins are counted in |
| `raid.lockdown_mins` | minutes | 10 | How long new members are kicked during a lockdown |
| `raid.min_account_days` | days | 0 (off) | Kick accounts younger than this |

Each kick sends the member a DM first, gets a case, and is posted to the mod log. Lockdowns post an alert to the mod log.

Staff end a lockdown with `/lockdown_end` (Discord) or `botctl raid lift <guild>`. The lockdown end time is stored in the database (`raid.lockdown_until`).

## Tickets (Phase 5)
| Key | Value | Purpose |
|---|---|---|
| `ticket.category` | category ID | Where ticket channels are made (set: 🎫 Tickets) |
| `ticket.staff_roles` | role IDs | Staff who can see every ticket and delete them (set: Moderators, Senior Mod, Admin) |

Members use `/ticket open <subject>`. The opener and staff can read the ticket. `/ticket close` (opener or staff) takes the opener's access away. `/ticket delete true` (staff) deletes it. The Open Ticket button on a report opens a staff-only ticket with the report details.

## Welcome, goodbye and role menus (Phase 6)
| Key | Value | Purpose |
|---|---|---|
| `welcome.enabled` / `welcome.channel` | true/false / channel ID | Welcome embed on join |
| `welcome.message` | text (max 1000) | Placeholders: {user} (mention), {username} (display name), {server}, {membercount}. Each message is an embed with the member's avatar. |
| `goodbye.enabled` / `goodbye.channel` | true/false / channel ID | Goodbye embed on leave (uses {username}) |
| `goodbye.message` | text | Same placeholders |
| `autorole.role` | role ID | Given to every new member |

Role menus: `botctl rolemenu post <guild> <channel> <single|multi> <role,role,...> <title...>`. Single: picking one removes the others. Multi: each button toggles its role. Up to 25 roles.

## Levels and coins (Phase 7)
| Key | Value | Default | Purpose |
|---|---|---|---|
| `xp.enabled` | true/false | off | XP from messages, /rank, /leaderboard |
| `xp.per_message` | number | 10 | XP per counted message |
| `xp.cooldown_secs` | seconds | 60 | Time between XP gains per member |
| `xp.multiplier` | number | 1 | Multiplies XP |
| `xp.ignore_channels` / `xp.ignore_roles` | ID lists | none | No XP there |
| `xp.levelup_messages` | true/false | on | Post a message when someone levels up |

Level n needs 100 x n^2 XP in total. Role rewards: `botctl xp reward add|remove <guild> <level> <role>`. A reward is given at its level and every level above.

## Moderation (Phase 4)
All `mod` commands use the same actions as the slash commands. The owner's console has no moderator, so the rank check is skipped, but the bot and the server owner can never be moderated. Destructive commands (kick, ban, tempban, softban, purge) need `--confirm`. A purge that scans more than 100 messages also needs `--confirm`.

| Command | What it does | Destructive |
|---|---|---|
| `mod warn <guild> <user> <reason...>` | Record a warning and DM the member | no |
| `mod timeout <guild> <user> <duration> <reason...>` | Time out (10m, 2h, 3d; max 28 days) | no |
| `mod kick <guild> <user> <reason...>` | Kick | **yes** |
| `mod ban <guild> <user> <reason...>` | Ban | **yes** |
| `mod tempban <guild> <user> <duration> <reason...>` | Ban, then auto-unban when the time is up | **yes** |
| `mod unban <guild> <user> <reason...>` | Remove a ban | no |
| `mod softban <guild> <user> <reason...>` | Ban and unban to clear 7 days of messages | **yes** |
| `mod purge <guild> <channel> <scan> [user:ID] [bots] [contains:TEXT]` | Delete matching messages among the last `scan` (max 1000; more than 100 needs `--confirm`) | **yes** |
| `mod slowmode <guild> <channel> <seconds>` | Slow mode (0 turns it off) | no |
| `mod lock <guild> <channel>` / `mod unlock <guild> <channel>` | Stop or allow sending in a channel | no |
| `mod nick <guild> <user> [nickname...]` | Set or clear (no nickname) a nickname | no |
| `mod case view <guild> <number>` | Show a case | no |
| `mod case reason <guild> <number> <reason...>` | Change a case reason (the old one is kept) | no |
| `mod history <guild> <user>` | All cases for a user | no |

Slash commands: `/warn`, `/timeout`, `/kick`, `/ban`, `/tempban`, `/unban`, `/softban`, `/purge`, `/slowmode`, `/lock`, `/unlock`, `/nick`, `/case view`, `/case reason`, `/history`, `/report`, and the **Report Message** menu on any message.

Reports go to `report.channel` with buttons: Dismiss, Warn, Timeout (1 hour), Ban, and Open Ticket (a stub until Phase 5).

## Permissions and names
| Command | What it does |
|---|---|
| `channels rename <channel> <name...>` | Rename a channel or category (emoji allowed) |
| `channels overwrite <channel> --role <id> [--allow P,..] [--deny P,..]` | Set one role's allow/deny on a channel or category |
| `roles perms <guild> <role> --perms P,..` | Set a role's permissions to exactly this list |

Permission names: VIEW_CHANNEL, SEND_MESSAGES, READ_MESSAGE_HISTORY, EMBED_LINKS, ATTACH_FILES, ADD_REACTIONS, MANAGE_MESSAGES, MANAGE_NICKNAMES, MANAGE_THREADS, KICK_MEMBERS, BAN_MEMBERS, MODERATE_MEMBERS, VIEW_AUDIT_LOG, MUTE_MEMBERS, DEAFEN_MEMBERS, MOVE_MEMBERS, CONNECT, SPEAK, ADMINISTRATOR.

## Phase 8 and 9 settings and commands (no botctl needed for most; these are slash commands)
| Setting | Value | Purpose |
|---|---|---|
| `starboard.channel` | channel ID | Where starred messages go (off if unset) |
| `starboard.threshold` | number (default 2) | Stars needed |
| `starboard.emoji` | a normal emoji (default ⭐) | The reaction that counts |
| `lanternfall.enabled` | true/false (default false) | LanternFall stats stub (no game API connected yet) |

Slash commands: `/giveaway start|end|reroll|list`, `/poll start|end`, `/remind`, `/reminders`, `/afk`, `/tag use|add|remove|list`,
`/autoresponse add|remove|list`, `/announce schedule|list|cancel`, `/help`, `/serverinfo`, `/userinfo`, `/avatar`, `/clear`.
Config file: `[backup] dir = "data/backups"`, `keep = 7`.

## Boosts
| Key | Value | Purpose |
|---|---|---|
| `boost.channel` | channel ID | Where the bot thanks new boosters (off if unset). Also posts when the server reaches a new level. |
| `boost.message` | text | Optional thank-you text. `{user}` = the booster, `{count}` = boosts the server has. |

## Giveaway settings
| Key | Value | Purpose |
|---|---|---|
| `giveaway.channel` | channel ID | `/giveaway start` posts here instead of the current channel |
| `giveaway.ping_role` | role ID | Pinged when a giveaway starts |

## YouTube new-video announcements
Reads a channel's public feed every 10 minutes (no API key). The first check only records existing videos, so nothing old is posted.
| Key | Value | Purpose |
|---|---|---|
| `youtube.id` | YouTube channel ID (`UC...`) | Turns it on |
| `youtube.channel` | channel ID | Where to post |
| `youtube.role` | role ID | Pinged with each new video (optional) |
| `youtube.name` | text | Name shown in the message (default: the YouTube channel's name) |
| `youtube.message` | text | Optional template with `{channel}`, `{title}`, `{url}` |
If more than 3 new videos appear at once, only the newest 3 are posted.
