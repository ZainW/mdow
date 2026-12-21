# AGENTS.md

- Always use `pnpm run` scripts — never invoke oxlint, oxfmt or tsc directly.
- Check the app's UI headlessly, on Linux or the Mac, from `apps/rune`: `cargo run -- --snap out.png --scene <name> FILE` (`--list-scenes` and `--help` list the rest).
