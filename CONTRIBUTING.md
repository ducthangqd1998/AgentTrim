# Contributing to AgentTrim

AgentTrim is a development preview for macOS, Windows, and Linux. Contributions that help verify provider layouts, improve the specification, or make the desktop workflow easier to understand are welcome. Please follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Choose a contribution

- **Research a provider layout.** Record the provider version, OS, filesystem, and documented source. Use a disposable test profile and provide a synthetic directory tree, expected byte counts, and known gaps. See the [research procedure](docs/research.md#validate-layouts-before-implementation).
- **Review a design.** Describe the user task, the proposed change, and how to verify it. Link to the relevant section of the [MVP specification](docs/mvp-spec.md) or [screen design](docs/ux.md).
- **Report a bug or propose a feature.** Search for an existing issue first. Choose the matching issue template and explain the impact. Send security reports privately via the [security policy](SECURITY.md).

Use synthetic examples in public issues and pull requests. Keep transcripts, credentials, real project paths, account details, and private provider logs out of submissions.

## Open a pull request

1. For substantial changes to provider scope, filesystem access, cleanup behavior, or architecture, open an issue with evidence and proposed acceptance criteria first.
2. Fork the repository, create a branch for one change, and update the relevant documentation or fixtures with it.
3. Run the checks in the [README](README.md#development-preview) (`pnpm build`, `cargo fmt`, `cargo clippy`, `cargo test`), check relative links, and review the rendered Markdown. For research, compare the expected results against the [acceptance criteria](docs/verification.md). List any checks you could not run.
4. Open a pull request with a short summary, a related issue if one exists, and the validation results. For provider research, include versions and a sanitized fixture or manifest.

See the [README](README.md#development-preview) for development and test commands. Contributions are made under the [Apache License 2.0](LICENSE).
