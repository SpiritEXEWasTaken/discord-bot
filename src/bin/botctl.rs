//! botctl: command-line admin client for the running bot. Talks to the Unix socket.
//! Output is short by default; add --json for the raw response.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use serde_json::{Value, json};

const USAGE: &str = "\
botctl - admin CLI for discord-bot

Usage: botctl [--socket PATH] [--dry-run] [--confirm] [--json] <command>

Commands:
  status
  channels list <guild>
  channels create <guild> <name> [--kind text|voice|category] [--category <id>] [--private-to <role>]...
  channels delete <channel> [--confirm]
  roles list <guild>
  roles create <guild> <name>
  roles delete <guild> <role> [--confirm]
  message send <channel> <text...>
  config get <guild> <key>
  config set <guild> <key> <value...>
  logs [lines]
  verify post <guild>
  automod slurs <guild>      (Discord's built-in Slurs preset)
  channels rename <channel> <name...>
  message pin <channel> <message>
  message delete <channel> <message>   (needs --confirm)
  sticky set <guild> <channel> <text...>   (bot keeps this message at the bottom)
  sticky remove <channel>
  sticky list <guild>
  channels overwrite <channel> --role <id> [--allow P,..] [--deny P,..]
  roles perms <guild> <role> --perms P,..   (sets the exact permission list)
  mod clear <guild> <channel> <all|1h|24h|7d|...>   (deletes all messages in the timeframe, keeps pinned; --dry-run counts)

Socket: --socket, or $BOTCTL_SOCKET, default data/admin.sock.
Destructive commands need --confirm. --dry-run shows what would happen.";

fn die(msg: &str) -> ! {
    eprintln!("botctl: {msg}");
    std::process::exit(1);
}

struct Opts {
    socket: String,
    dry_run: bool,
    confirm: bool,
    json: bool,
    kind: Option<String>,
    category: Option<String>,
    private_to: Vec<String>,
    role: Option<String>,
    allow: Option<String>,
    deny: Option<String>,
    perms: Option<String>,
    pos: Vec<String>,
}

fn parse_args() -> Opts {
    let mut o = Opts {
        socket: std::env::var("BOTCTL_SOCKET").unwrap_or_else(|_| "data/admin.sock".into()),
        dry_run: false,
        confirm: false,
        json: false,
        kind: None,
        category: None,
        private_to: Vec::new(),
        role: None,
        allow: None,
        deny: None,
        perms: None,
        pos: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => o.socket = args.next().unwrap_or_else(|| die("--socket needs a path")),
            "--kind" => o.kind = Some(args.next().unwrap_or_else(|| die("--kind needs a value"))),
            "--category" => o.category = Some(args.next().unwrap_or_else(|| die("--category needs an ID"))),
            "--private-to" => o.private_to.push(args.next().unwrap_or_else(|| die("--private-to needs a role ID"))),
            "--role" => o.role = Some(args.next().unwrap_or_else(|| die("--role needs a role ID"))),
            "--allow" => o.allow = Some(args.next().unwrap_or_else(|| die("--allow needs permission names"))),
            "--deny" => o.deny = Some(args.next().unwrap_or_else(|| die("--deny needs permission names"))),
            "--perms" => o.perms = Some(args.next().unwrap_or_else(|| die("--perms needs permission names"))),
            "--dry-run" => o.dry_run = true,
            "--confirm" => o.confirm = true,
            "--json" => o.json = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => o.pos.push(arg),
        }
    }
    o
}

/// Turns the positional words into (admin command, args).
fn build(o: &Opts) -> Result<(String, Value), String> {
    let p: Vec<&str> = o.pos.iter().map(String::as_str).collect();
    let need = |n: usize| if p.len() >= n { Ok(()) } else { Err(USAGE.to_string()) };
    match p.as_slice() {
        ["status"] => Ok(("status".into(), json!({}))),
        ["channels", "list", g, ..] => Ok(("channels.list".into(), json!({ "guild": g }))),
        ["channels", "create", g, name, ..] => {
            let mut args = json!({ "guild": g, "name": name });
            if let Some(k) = &o.kind {
                args["kind"] = json!(k);
            }
            if let Some(c) = &o.category {
                args["category"] = json!(c);
            }
            if !o.private_to.is_empty() {
                args["private_to"] = json!(o.private_to);
            }
            Ok(("channels.create".into(), args))
        }
        ["channels", "delete", c, ..] => Ok(("channels.delete".into(), json!({ "channel": c }))),
        ["mod", act @ ("warn" | "kick" | "ban" | "softban" | "unban"), g, u, rest @ ..] => {
            Ok(("mod.run".into(), json!({ "action": act, "guild": g, "user": u, "reason": rest.join(" ") })))
        }
        ["mod", act @ ("timeout" | "tempban"), g, u, d, rest @ ..] => {
            Ok(("mod.run".into(), json!({ "action": act, "guild": g, "user": u, "duration": d, "reason": rest.join(" ") })))
        }
        ["mod", "nick", g, u, rest @ ..] => {
            let nick = rest.join(" ");
            Ok(("mod.run".into(), json!({ "action": "nick", "guild": g, "user": u, "nickname": nick, "reason": "Nickname changed from botctl" })))
        }
        ["mod", "clear", g, c, window] => {
            Ok(("mod.run".into(), json!({ "action": "clear", "guild": g, "channel": c, "window": window })))
        }
        ["mod", "purge", g, c, n, rest @ ..] => {
            Ok(("mod.run".into(), json!({ "action": "purge", "guild": g, "channel": c, "scan": n, "filter": rest })))
        }
        ["mod", "slowmode", g, c, s] => Ok(("mod.run".into(), json!({ "action": "slowmode", "guild": g, "channel": c, "seconds": s }))),
        ["mod", act @ ("lock" | "unlock"), g, c] => Ok(("mod.run".into(), json!({ "action": act, "guild": g, "channel": c }))),
        ["mod", "case", "view", g, n] => Ok(("mod.run".into(), json!({ "action": "case.view", "guild": g, "number": n }))),
        ["mod", "case", "reason", g, n, rest @ ..] => {
            Ok(("mod.run".into(), json!({ "action": "case.reason", "guild": g, "number": n, "reason": rest.join(" ") })))
        }
        ["ticket", "panel", c] => Ok(("ticket.panel".into(), json!({ "channel": c }))),
        ["rolemenu", "post", g, c, mode, roles, title @ ..] if !title.is_empty() => Ok((
            "rolemenu.post".into(),
            json!({ "guild": g, "channel": c, "mode": mode, "roles": roles, "title": title.join(" ") }),
        )),
        ["xp", "reward", act @ ("add" | "remove"), g, l, r] => Ok((
            format!("xp.reward.{act}"),
            json!({ "guild": g, "level": l, "role": r }),
        )),
        ["raid", "lift", g] => Ok(("raid.lift".into(), json!({ "guild": g }))),
        ["mod", "clear-strikes", g, u] => Ok(("mod.run".into(), json!({ "action": "strikes.clear", "guild": g, "user": u }))),
        ["mod", "history", g, u] => Ok(("mod.run".into(), json!({ "action": "history", "guild": g, "user": u }))),
        ["roles", "list", g, ..] => Ok(("roles.list".into(), json!({ "guild": g }))),
        ["roles", "create", g, name, ..] => Ok(("roles.create".into(), json!({ "guild": g, "name": name }))),
        ["roles", "delete", g, r, ..] => Ok(("roles.delete".into(), json!({ "guild": g, "role": r }))),
        ["roles", "rename", g, r, rest @ ..] if !rest.is_empty() => {
            Ok(("roles.style".into(), json!({ "guild": g, "role": r, "name": rest.join(" ") })))
        }
        ["roles", "color", g, r, hex] => Ok(("roles.style".into(), json!({ "guild": g, "role": r, "color": hex }))),
        ["roles", "hoist", g, r, v] => {
            let hoist = match *v {
                "on" | "yes" | "true" => true,
                "off" | "no" | "false" => false,
                _ => return Err(USAGE.to_string()),
            };
            Ok(("roles.style".into(), json!({ "guild": g, "role": r, "hoist": hoist })))
        }
        ["roles", "edit", g, r] => Ok(("roles.edit".into(), json!({ "guild": g, "role": r, "allow": o.allow, "deny": o.deny }))),
        ["roles", "position", g, order] => Ok(("roles.position".into(), json!({ "guild": g, "order": order }))),
        ["members", "give-role", g, u, r] => Ok(("members.role_add".into(), json!({ "guild": g, "user": u, "role": r }))),
        ["members", "take-role", g, u, r] => Ok(("members.role_remove".into(), json!({ "guild": g, "user": u, "role": r }))),
        ["message", "send", c, rest @ ..] if !rest.is_empty() => {
            Ok(("message.send".into(), json!({ "channel": c, "content": rest.join(" ") })))
        }
        ["config", "get", g, k, ..] => Ok(("config.get".into(), json!({ "guild": g, "key": k }))),
        ["config", "set", g, k, rest @ ..] if !rest.is_empty() => {
            Ok(("config.set".into(), json!({ "guild": g, "key": k, "value": rest.join(" ") })))
        }
        ["verify", "post", g, ..] => Ok(("verify.post".into(), json!({ "guild": g }))),
        ["message", "delete", c, m] => Ok(("message.delete".into(), json!({ "channel": c, "message": m }))),
        ["sticky", "set", g, c, rest @ ..] if !rest.is_empty() => {
            Ok(("sticky.set".into(), json!({ "guild": g, "channel": c, "content": rest.join(" ") })))
        }
        ["sticky", "remove", c] => Ok(("sticky.remove".into(), json!({ "channel": c }))),
        ["sticky", "list", g] => Ok(("sticky.list".into(), json!({ "guild": g }))),
        ["message", "pin", c, m] => Ok(("message.pin".into(), json!({ "channel": c, "message": m }))),
        ["channels", "rename", c, rest @ ..] if !rest.is_empty() => {
            Ok(("channels.rename".into(), json!({ "channel": c, "name": rest.join(" ") })))
        }
        ["channels", "overwrite", c] => {
            let role = o.role.clone().unwrap_or_else(|| die("channels overwrite needs --role <id>"));
            Ok(("channels.overwrite".into(), json!({ "channel": c, "role": role, "allow": o.allow, "deny": o.deny })))
        }
        ["roles", "perms", g, r] => {
            let perms = o.perms.clone().unwrap_or_default();
            Ok(("roles.permissions".into(), json!({ "guild": g, "role": r, "permissions": perms })))
        }
        ["automod", "slurs", g, ..] => Ok(("automod.slurs".into(), json!({ "guild": g }))),
        ["logs", ..] => {
            let lines: u64 = p.get(1).and_then(|s| s.parse().ok()).unwrap_or(50);
            Ok(("logs.tail".into(), json!({ "lines": lines })))
        }
        _ => {
            need(1)?;
            Err(USAGE.to_string())
        }
    }
}

fn send(socket: &str, req: &Value) -> Result<Value, String> {
    let mut stream = UnixStream::connect(socket)
        .map_err(|e| format!("cannot reach the bot at {socket} ({e}). Is it running?"))?;
    let mut line = req.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    BufReader::new(stream).read_line(&mut resp).map_err(|e| e.to_string())?;
    serde_json::from_str(&resp).map_err(|e| format!("bad response from bot: {e}"))
}

fn print_human(cmd: &str, data: &Value) {
    match cmd {
        "status" => println!(
            "{} online for {}s",
            data["bot"].as_str().unwrap_or("bot"),
            data["uptime_secs"].as_u64().unwrap_or(0)
        ),
        "channels.list" | "roles.list" => {
            for item in data.as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let extra = match (item["kind"].as_str(), item["managed"].as_bool()) {
                    (Some(kind), _) => kind.to_string(),
                    (None, Some(true)) => "managed".to_string(),
                    _ => String::new(),
                };
                println!("{}  {}  {}", item["id"], item["name"].as_str().unwrap_or(""), extra);
            }
        }
        _ => println!("{data}"),
    }
}

fn main() {
    let o = parse_args();
    let (cmd, args) = match build(&o) {
        Ok(v) => v,
        Err(usage) => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    let req = json!({ "cmd": cmd, "args": args, "dry_run": o.dry_run, "confirm": o.confirm });
    let resp = send(&o.socket, &req).unwrap_or_else(|e| die(&e));

    if o.json {
        println!("{resp}");
        return;
    }
    if resp["ok"].as_bool() == Some(true) {
        print_human(&cmd, &resp["data"]);
    } else {
        die(resp["error"].as_str().unwrap_or("unknown error"));
    }
}
