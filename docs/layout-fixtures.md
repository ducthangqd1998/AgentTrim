# Initial layout fixtures

These synthetic fixtures document the layouts used by the Linux development build. They are based on public provider documentation and upstream source, with no live profile verification yet. See [provider research](research.md).

| Provider | Evidence | Fixture and expected result |
| --- | --- | --- |
| Codex CLI | Layout and plain/compressed naming confirmed in OpenAI's tagged `0.171.0` source. | `sessions/2026/11/20/` and `archived_sessions/` hold three files of 192, 256 and 64 bytes. Two have a valid `cwd` and one has invalid metadata. Total 512 bytes. A separate fixture observes a plain/compressed pair as one conversation with two file contributions. |
| Antigravity App | Google documents `brain/<conversationId>` and its transcript path. Community code identifies a separate `conversations/` store. The correspondence and byte coverage on App `2.32.0` remain open. | A synthetic UUID shape under `brain/` holds a 120-byte transcript and a 40-byte artifact. Total 160 bytes under `Unassigned`. The initial scan measures the `brain/` subtree only. |

The combined baseline is four conversation entries and 672 logical bytes. Rust integration tests construct and remove their own temporary fixtures. For the first interactive walkthrough, the app also offers a synthetic inventory without accessing either provider.

On the initial Linux development host, a warm tmpfs run measured 10,000 small synthetic Codex rollouts in 178 ms. A separate run cancelled successfully after its first throttled progress update at 128 ms from scan start. These are scanner-core observations for one fixture and environment. They do not establish disk-scan performance or a cancellation latency target.
