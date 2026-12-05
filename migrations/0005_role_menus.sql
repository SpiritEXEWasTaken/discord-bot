-- Phase 6: reaction/button role menus. A menu is a message with one button per role.
-- mode: 'single' (picking one removes the others) or 'multi' (each button toggles its role).
CREATE TABLE IF NOT EXISTS role_menus (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL REFERENCES guilds (guild_id) ON DELETE CASCADE,
    channel_id INTEGER NOT NULL,
    message_id INTEGER,
    title      TEXT    NOT NULL,
    mode       TEXT    NOT NULL DEFAULT 'multi',
    created_at TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS role_menu_options (
    menu_id INTEGER NOT NULL REFERENCES role_menus (id) ON DELETE CASCADE,
    role_id INTEGER NOT NULL,
    PRIMARY KEY (menu_id, role_id)
);
