# Contributing

Thanks for helping! This is a small project; keep changes small and focused.

- **Build and test:** `cargo test` must pass. Use `cargo check` while working and a release build only when you're done.
- **Licences:** this project is AGPL-3.0. Only add dependencies with AGPL-3.0-compatible licences (MIT, Apache-2.0, BSD, ISC, Zlib). By contributing you agree your changes are licensed AGPL-3.0. Run `cargo deny check`.
- **No secrets or server data in code:** tokens go in `.env`, server IDs and channels go in settings (`botctl config set`).
- **Tests:** anything that matches or filters user input needs a unit test. Keep logic in small pure functions (see `src/*/rules.rs`).
- **Safety:** destructive actions need `--confirm` (botctl) or a confirm step, and a `--dry-run` where it makes sense. Check permissions on every moderation command.
- **Style:** `cargo fmt`, short comments that say *why*, user-facing text in plain language.
- **Docs:** add new settings and botctl commands to `CLI.md`.

Please say in your pull request if AI helped write it.
