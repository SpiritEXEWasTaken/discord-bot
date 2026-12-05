#!/usr/bin/env bash
# Installs discord-bot as a systemd service. Run as root (e.g. `sudoine deploy/install-service.sh`).
# Usage: install-service.sh <binary> <source-dir> [admin-user]
# admin-user (optional) is added to the discord-bot group so botctl can reach the socket.
set -euo pipefail

BIN_SRC="${1:?usage: install-service.sh <binary> <source-dir> [admin-user]}"
SRC_DIR="${2:?usage: install-service.sh <binary> <source-dir> [admin-user]}"
ADMIN_USER="${3:-}"
INSTALL_DIR=/opt/discord-bot
SVC=discord-bot.service

if [ "$(id -u)" -ne 0 ]; then
    echo "Must run as root." >&2
    exit 1
fi

# Dedicated, unprivileged system user with no login shell.
if ! id discord-bot >/dev/null 2>&1; then
    useradd --system --home-dir "$INSTALL_DIR" --shell /usr/sbin/nologin discord-bot
fi
if [ -n "$ADMIN_USER" ]; then
    usermod -aG discord-bot "$ADMIN_USER"
fi

install -d -o discord-bot -g discord-bot -m 750 "$INSTALL_DIR" "$INSTALL_DIR/data" "$INSTALL_DIR/logs"
install -o root -g root -m 755 "$BIN_SRC" "$INSTALL_DIR/discord-bot"
install -o discord-bot -g discord-bot -m 640 "$SRC_DIR/config.toml" "$INSTALL_DIR/config.toml"
# The service's admin socket lives in /run so botctl can reach it without access to /opt.
if ! grep -q '^\[admin\]' "$INSTALL_DIR/config.toml"; then
    printf '\n[admin]\nsocket = "/run/discord-bot/admin.sock"\n' >> "$INSTALL_DIR/config.toml"
fi
install -o discord-bot -g discord-bot -m 600 "$SRC_DIR/.env" "$INSTALL_DIR/.env"
install -o discord-bot -g discord-bot -m 644 "$SRC_DIR/data/banned_words.txt" "$INSTALL_DIR/data/banned_words.txt"
install -o root -g root -m 644 "$SRC_DIR/deploy/$SVC" "/etc/systemd/system/$SVC"

systemctl daemon-reload
systemctl enable "$SVC"
# restart (not just start) so a running service picks up the new binary and config.
systemctl restart "$SVC"
sleep 5
systemctl --no-pager --lines=0 status "$SVC" || true
