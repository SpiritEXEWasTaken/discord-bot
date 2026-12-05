#!/usr/bin/env bash
# Asks for the Discord bot token (hidden input) and writes it to .env (chmod 600).
# The token is never printed or logged. Run it from a terminal: ./scripts/set-token.sh
set -euo pipefail

cd "$(dirname "$0")/.."
ENV_FILE=".env"

if [ -f "$ENV_FILE" ]; then
    read -r -p "$ENV_FILE already exists. Overwrite it? [y/N] " answer
    case "$answer" in
        y|Y) ;;
        *) echo "Left $ENV_FILE unchanged."; exit 0 ;;
    esac
fi

read -r -s -p "Paste the bot token (input is hidden): " token
echo

# Trim surrounding whitespace (pasted tokens often carry a trailing newline or space).
token="$(printf '%s' "$token" | tr -d '[:space:]')"

if [ -z "$token" ]; then
    echo "No token entered. Nothing written." >&2
    exit 1
fi

# umask first so the file is never readable by others, even for a moment.
(umask 077 && printf 'DISCORD_TOKEN=%s\n' "$token" > "$ENV_FILE")
chmod 600 "$ENV_FILE"
unset token

echo "Saved to $(pwd)/$ENV_FILE (permissions: $(stat -c '%a' "$ENV_FILE"))."
