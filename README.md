# AgentTrim

AgentTrim is a planned local-first desktop app for finding out how much space AI coding agents use, with a breakdown by provider, project, and conversation.

> [!NOTE]
> **Status: Linux development preview.** The read-only scanner and desktop UI are available from source. Provider layouts are covered by synthetic fixtures. Compatibility on real installations is still being validated.

## Development preview

Install Rust, Node.js, pnpm, and the [Tauri Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux). The scanner requires Linux with `openat2` support.

```sh
pnpm install --frozen-lockfile
pnpm tauri dev
```

Select **View sample data** to explore the UI without scanning provider data. For a local scan, review the enabled sources in **Settings** and select **Scan now**. To preview the UI alone in a browser, run `pnpm dev --host 127.0.0.1`. Browser preview uses a synthetic inventory.

```sh
pnpm build
cargo test --workspace --locked --manifest-path src-tauri/Cargo.toml
```

## Storage coverage

- Scan selected local storage on demand and report logical file sizes.
- Browse conversations and artifacts where the storage layout can be verified. Group conversations by project when reliable metadata is available and show the rest as **Unassigned**.
- Sort by size or last modification, configure exclusions, and see when scan coverage is incomplete.
- Keep provider data on the device and use read-only access within the selected scope.

| Provider | Preview scan scope | Project mapping |
| --- | --- | --- |
| OpenAI Codex CLI | Plain and compressed rollouts in `sessions/` and `archived_sessions/` under `CODEX_HOME` or the default `~/.codex/`. | Group by the working directory recorded in a plain rollout header. |
| Google Antigravity App | Experimental inventory of recognized conversation directories under `~/.gemini/antigravity/brain/`. | Show conversation IDs under **Unassigned** while historical project mapping is being researched. |

Linux is the first validation target. macOS and Windows are planned targets with separate compatibility checks. [Provider research](docs/research.md) · [Fixture coverage](docs/layout-fixtures.md)

## Roadmap

1. **Storage visibility.** Validate provider layouts and build the read-only scanner, Projects view, and Settings. The proposed stack is Tauri 2, Rust, Preact, and TypeScript.
2. **Manual cleanup.** Validate provider-supported operations. Design previews for affected data and estimated reclaimable space, then verify any recovery path before offering it.
3. **Retention.** Explore per-project policies, exclusions for pinned or active sessions, and opt-in scheduled jobs.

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

AgentTrim is an independent project. Google and OpenAI do not sponsor or endorse it. Antigravity and Codex are trademarks of their respective owners.
