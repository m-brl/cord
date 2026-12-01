# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

There is no global Rust toolchain: run everything through the Nix dev shell (`flake.nix`).

```sh
nix develop -c cargo build --workspace
nix develop -c cargo test --workspace
nix develop -c cargo test -p cord-http                 # one crate
nix develop -c cargo test -p cord-core --test client   # one integration test file
nix develop -c cargo test -p cord-cache some_test_name # one test by name
nix develop -c cargo clippy --workspace --all-targets
nix develop -c cargo fmt --all
nix develop -c cargo run -p cord-tui                   # full-screen frontend
nix develop -c cargo run -p cord-cli -- <command>      # one command per invocation
```

Workspace lints: `unsafe_code = "forbid"`, `missing_debug_implementations = "warn"`, clippy `all` warn. Dependencies are declared once in the root `Cargo.toml` (`[workspace.dependencies]`) and used as `foo.workspace = true`.

## Conventions

- **No hardcoding.** Never special-case a particular input, string, pattern, ID or value to make one example work (a literal emoticon, a user name, a channel ID, an expected output…). Find the general rule that produces the right result, and put what is really configurable in a parameter or a config file. If a fix only works for the example that exposed the bug, it is the wrong fix.
- **A backslash is text.** In message content `\` is shown as typed, never swallowed as an escape; the markdown parser only uses it to keep the punctuation right after it from being a mark.

## Architecture

A Discord **user-client** (not bot) library split into small crates, with frontends and optional behaviors on top. Workspace members: `crates/*` (libraries), `modules/behavior/*`, `modules/frontend/*`.

Dependency layering (lower never depends on higher):

- `cord-model` — pure Discord data types, no IO; must tolerate unknown/missing fields since user-client payloads change often.
- `cord-identity` — how we present ourselves to Discord (client properties, user agent, build number, endpoints), mirroring the official web client so traffic looks like a browser session.
- `cord-auth` — `TokenSource` trait: where the token comes from (file, env, …). New login methods are new implementations.
- `cord-remote-auth` — QR-code login (remote auth gateway + RSA key); emits `Step`s for the caller to display.
- `cord-gateway` — WebSocket connection. Logic lives in small pure state machines (`heartbeat`, `session`, `reconnect`, `close_code`, `inflate`, `decoder`); `connection` only orchestrates them over a `transport::WsTransport` (swappable in tests).
- `cord-http` — REST client: `HttpClient` composes `headers`, `ratelimit`, `transport`; typed endpoints are thin `impl HttpClient` blocks, one file per area in `endpoints/`.
- `cord-cache` — state rebuilt from gateway events. One store per entity implementing `ApplyEvent`; `Cache` fans every event to each store. `MessageDb` (`disk.rs`) persists recent messages in SQLite.
- `cord-behavior` — `Behavior` trait: transforms message text outgoing (before send) and incoming (before cache/UI). Modules implement the trait and never depend on the core.
- `cord-core` — **the only crate a frontend depends on.** `ClientBuilder` wires token source, identity, gateway, REST, cache and behaviors into a `Client`, which exposes cache reads, a `ClientEvent` stream (emitted *after* the cache is updated, via `event_pump`), and user commands.

Modules:

- `modules/behavior/gpg` (`cord-gpg`) — OpenPGP encryption of 1:1 DMs, shells out to the `gpg` binary; SQLite `LinkStore` maps Discord users to key fingerprints.
- `modules/captcha/browser` (`cord-captcha-browser`) — `CaptchaSolver` (trait in `cord-http`; `HttpClient` retries once with the solution) that serves the hCaptcha challenge on a one-off `127.0.0.1` page opened in the user's browser.
- `modules/frontend/cli` — non-interactive, one command per invocation.
- `modules/frontend/tui` — ratatui/crossterm UI (`state`, `action`, `keymap`, `ui`, `events`, `tasks`…). Frontends choose which behaviors to register on the `ClientBuilder`.

HTTP and gateway tests use `wiremock` / fake transports rather than the real Discord.
