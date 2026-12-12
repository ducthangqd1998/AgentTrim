# AgentTrim

AgentTrim is a local-first desktop app that shows how much space AI coding agents use, with a breakdown by provider, project, and conversation, and trims it with reviewable cleanup rules.

> [!NOTE]
> **Status: development preview for macOS, Windows, and Linux.** Preview installers are on the [Releases](https://github.com/ducthangqd1998/AgentTrim/releases) page. Provider layouts are covered by synthetic fixtures. Compatibility on real installations is still being validated.

## Install

Download the installer for your OS from [Releases](https://github.com/ducthangqd1998/AgentTrim/releases): a `.dmg` for macOS (Apple silicon or Intel), a `-setup.exe` or `.msi` for Windows, and a `.deb`, `.rpm`, or `.AppImage` for Linux. Preview builds are not signed yet. On macOS, open the app the first time with right-click › **Open**. On Windows, SmartScreen may ask you to confirm.

Releases are built by the [Release workflow](.github/workflows/release.yml) when a `v*` tag that matches the version in `src-tauri/tauri.conf.json` is pushed. To build installers locally, run `pnpm tauri build`.

## Development preview

Install Rust, Node.js, pnpm, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. The scanner runs on macOS, Windows, and Linux 5.6 or later.

```sh
pnpm install --frozen-lockfile
pnpm tauri dev
```

Select **View sample data** to explore the UI without scanning provider data. For a local scan, review the enabled sources in **Settings** and select **Scan now**. To preview the UI alone in a browser, run `pnpm dev --host 127.0.0.1`. Browser preview uses a synthetic inventory.

```sh
pnpm build
cargo fmt --all --check --manifest-path src-tauri/Cargo.toml
cargo clippy --workspace --locked --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --workspace --locked --manifest-path src-tauri/Cargo.toml
```

These are the checks CI runs. `pnpm build` also type-checks the UI. A few tests run the real `codex` and `agy` binaries against throwaway data and are ignored by default: `cargo test --manifest-path src-tauri/Cargo.toml -- --ignored`. The Antigravity one needs `AGENTTRIM_AGY_SAMPLE` set to a copy of a conversation `.db` file.

## Storage coverage

- Scan selected local storage on demand and report logical file sizes.
- Browse conversations and artifacts where the storage layout can be verified. Group conversations by project when reliable metadata is available and show the rest as **Unassigned**.
- Sort by size or last modification, configure exclusions, and see when scan coverage is incomplete.
- Keep provider data on the device. Scans are read-only within the selected scope.
- Delete selected conversations, or every conversation in a project. Codex and Antigravity delete through their own commands after a backup copy goes to the Trash. Claude Code sessions move to the Trash; sessions open in Claude Code are skipped. A progress bar shows each conversation as it is deleted.
- Set cleanup rules per provider (an age limit and a size limit) and per project (always keep, or its own age). Rules never delete anything until you review and apply them, unless you turn on a schedule.

| Provider | Preview scan scope | Project mapping |
| --- | --- | --- |
| OpenAI Codex CLI | Plain and compressed rollouts in `sessions/` and `archived_sessions/` under `CODEX_HOME` or the default `~/.codex/`. | Group by the working directory recorded in a plain rollout header. |
| Google Antigravity App | Experimental inventory of the conversation store `conversations/<id>.db` or `.pb` (measured from metadata, never opened) and the artifact folders `brain/<id>/` under `~/.gemini/antigravity/`. | Experimental: label a conversation with the first local folder in `workspace_uris` from `conversation_summaries.db`, copied into memory through the validated file handle. Rows still in the WAL, and conversations without a usable record, stay under **Unassigned**. |
| Claude Code | Session transcripts `projects/<folder>/<id>.jsonl`, their subagent and tool-result folders `projects/<folder>/<id>/`, and file backups `file-history/<id>/` under `CLAUDE_CONFIG_DIR` or the default `~/.claude/`. Memory folders, settings, and the history file are not counted. | Group by the working directory in the first transcript record that has one. A transcript that cannot be read takes the label of another in the same folder. File backups without a transcript stay under **Unassigned**. |
| Gemini CLI (read-only, off by default) | Session files `<project-hash>/chats/session-*.json` under `~/.gemini/tmp/`, measured from metadata and never opened. AgentTrim never deletes from this source, by hand or by rule. The layout comes from public documentation and is not yet verified against a real profile. | None: the project hash cannot be turned back into a path, so every session is **Unassigned**. |

The scanner confines every read to the selected root on each OS. Linux uses `openat2` to refuse links and mount crossings. macOS opens each component relative to its parent with `O_NOFOLLOW` and compares devices. Windows opens each component relative to its parent handle with `NtCreateFile`, never follows reparse points such as symbolic links and junctions, and compares volumes. CI runs the scanner tests on all three. Real provider installations are still being validated on each OS. [Provider research](docs/research.md)

## Roadmap

1. **Storage visibility.** Validate provider layouts and build the read-only scanner, Projects view, and Settings, on Tauri 2, Rust, Preact, and TypeScript.
2. **Manual cleanup.** Preview: delete conversations from a project through provider tooling, with a reclaim estimate, a confirmation sheet, a backup in the Trash, and live progress. See [Cleanup](docs/mvp-spec.md#cleanup).
3. **Retention.** Preview: per-provider cleanup rules with an age limit and a size limit, per-project exceptions (always keep, or a project's own age), and a review before anything is deleted. A project's review covers only that project. Rules run when applied, or on an opt-in schedule: when AgentTrim opens or daily while it is open, optionally only when free space is low. See [Cleanup rules](docs/mvp-spec.md#cleanup-rules).

## Documentation

- [Provider research and evidence](docs/research.md)
- [MVP technical specification](docs/mvp-spec.md)
- [Desktop screen design](docs/ux.md)
- [Visual system and appearance modes](DESIGN.md)
- [Verification and acceptance criteria](docs/verification.md)

## Contributing

Provider-layout research, synthetic fixtures, and design reviews are the current priorities. Start with the [contribution guide](CONTRIBUTING.md) and [code of conduct](CODE_OF_CONDUCT.md). For security issues, follow the [security policy](SECURITY.md).

## License

This repository is licensed under the [Apache License 2.0](LICENSE).

AgentTrim is an independent project. Anthropic, Google, and OpenAI do not sponsor or endorse it. Antigravity, Claude, Codex, and Gemini are trademarks of their respective owners.
