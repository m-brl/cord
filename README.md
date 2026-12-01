# cord

> [!WARNING]
> **Use at your own risk.** Discord's [Terms of Service](https://discord.com/terms) prohibit third-party clients and any automation of a user account ("self-bots"). Using `cord` with your account can get it **rate-limited, flagged, suspended or permanently banned**, and the authors accept no responsibility for it. `cord` mirrors the official web client's identity so its traffic looks like a browser session, but nothing guarantees it will go unnoticed. This project is not affiliated with or endorsed by Discord. Do not use an account you cannot afford to lose.

A Discord **user-client** (not a bot) written in Rust: a small set of libraries that talk to Discord the way the official web client does, plus a full-screen terminal UI and a command-line frontend built on top.

## Features

- **Terminal UI** (`cord-tui`): vim-style modal interface (normal / insert / select / search modes) with a server and DM sidebar, message view, member list, replies, file attachments (including pasting a file or image from the clipboard), status and custom status, pinned servers, and a built-in help panel (`?`). `/` searches people (`@`), channels (`#`), servers (`*`) and, with `"`, the cached messages.
- **Command line** (`cord-cli`): non-interactive, one command per invocation. `count` loads new messages and prints the number of unread ones; `search [-n <count>] <word>...` prints the cached messages that contain the words, newest first; `join <invite>` and `create <name>...` work like the TUI commands below.
- **Joining and creating servers**: `:join <invite>` joins the server an invite leads to (a code, or a link such as `https://discord.gg/abc`), the way the web client does. Discord sometimes answers a join with a captcha: see **Captchas** below. `:create <name>` creates a server you own, with Discord's default channels. The new server shows up in the sidebar as soon as the gateway announces it.
- **Captchas**: when Discord asks for a captcha (logging in with the QR code, joining a server, a friend request…), a local page with the challenge opens in your browser (`xdg-open`). Solve it there and the request goes through. The page's address is also shown in the status line (TUI) or on stderr (CLI), in case the browser does not open.
- **QR-code login**: with no stored token, the frontends start the remote-auth flow and show a QR code to scan with the Discord mobile app.
- **Discord markdown**: bold, italic, underline, strikethrough, inline code, code blocks, quotes and spoilers (hidden as `█`) are rendered, not shown as raw markers.
- **Snippets**: `;shrug` in a message expands to text you defined (see below), and Tab completes the name while you write.
- **Voice channels (read-only)**: the sidebar lists the voice and stage channels of a server with who is connected to each, and whether they are muted, deafened or sharing their screen. `cord` does not join voice or carry any audio.
- **Server events**: an expanded server shows one line, `N events` (greyed out when there are none). Enter on it opens a window with the scheduled events of the server, soonest first, their start time (UTC) or `now`, and the details of the one under the cursor (place, interested, description). `l` there says you are interested in it (again to take it back; a green `✔ interested` marks yours). Events that are over or canceled disappear. You cannot create them.
- **Local message cache**: recent messages are persisted in SQLite so they survive restarts.
- **Optional behaviors**: message transformers that plug in without touching the core. The first one is OpenPGP encryption and signing of 1:1 DMs (see below).

### PGP-encrypted DMs

The `cord-gpg` module encrypts and signs messages with OpenPGP by shelling out to the `gpg` binary, which must be installed and on `PATH`. A SQLite store maps Discord users to key fingerprints. In the TUI:

| Command | Effect |
| --- | --- |
| `:gpg` | link a key to a member of the open channel, or to yourself |
| `:sign` | sign the next message (again to undo) |
| `:encrypt` | encrypt the next message for the DM or group's members and you (again to undo) |

Incoming PGP messages are shown as-is; select one (`s`) and press `Enter` to decrypt and verify it.

### Snippets

The `cord-snippets` module expands `;name` in the messages you send. Define them in `$XDG_CONFIG_HOME/cord/snippets` (or `~/.config/cord/snippets`), one per line:

```text
# name = expansion
shrug = ¯\_(ツ)_/¯
sig   = Best regards,\nMathieu
hello = Hello {1}, it is {time} UTC!
```

- In an expansion, `\n` is a line feed and `\\` a backslash. `{1}` to `{9}` are the arguments of `;hello(Bob)`; `{date}`, `{time}`, `{datetime}` (UTC) and `{now}` (a Discord timestamp, shown in each reader's time zone) are filled in when the message is sent. `{{` and `}}` are literal braces.
- A trigger is a `;` that starts a word. Unknown names, code and `\;` are left alone, and an expansion is not expanded again.
- Tab completes the name (`;sh` then Tab), and lists the choices with what they expand to.
- A missing file means no snippets; a line that cannot be read stops the TUI at startup, with its line number, rather than sending `;name` as is.

## Getting started

There is no global Rust toolchain requirement: the repository ships a Nix flake with everything needed (`cargo`, `rustc`, `clippy`, `rustfmt`, `rust-analyzer`, `pkg-config`).

```sh
nix develop -c cargo run -p cord-tui                 # full-screen frontend
nix develop -c cargo run -p cord-cli -- count        # print the unread message count
nix develop -c cargo run -p cord-cli -- search deploy # print the cached messages containing "deploy"
```

Without Nix, any Rust toolchain at 1.85 or newer (edition 2024) works, with `pkg-config` installed.

On first launch there is no token yet, so a QR code is printed (CLI) or shown (TUI). Scan it with the Discord mobile app. The token and starred conversations are stored in `$XDG_STATE_HOME/cord/state.db` (or `~/.local/state/cord/state.db`); the message cache goes under `$XDG_CACHE_HOME` (falling back to `$HOME`). Logging is controlled by `RUST_LOG` (default `warn`).

## Development

```sh
nix develop -c cargo build --workspace
nix develop -c cargo test --workspace
nix develop -c cargo clippy --workspace --all-targets
nix develop -c cargo fmt --all
```

CI (`.github/workflows/ci.yml`) runs `cargo fmt --check`, `cargo clippy -D warnings` and the unit tests on every push to `master` and on pull requests.

HTTP and gateway tests use `wiremock` and fake transports, never the real Discord.

## Architecture

The project is a Cargo workspace. Lower layers never depend on higher ones.

| Crate | Role |
| --- | --- |
| `cord-model` | Pure Discord data types, no IO. Tolerates unknown or missing fields, since user-client payloads change often. |
| `cord-identity` | How we present ourselves to Discord: client properties, user agent, build number, endpoints. |
| `cord-auth` | `TokenSource` trait: where the token comes from (file, environment, ...). |
| `cord-remote-auth` | QR-code login (remote-auth gateway and RSA key). Emits steps for the caller to display. |
| `cord-gateway` | WebSocket connection, built from small pure state machines (heartbeat, session, reconnect, close codes, inflate, decoder) orchestrated over a swappable transport. |
| `cord-http` | REST client: rate limiting, headers, transport, and typed endpoints, one file per area. A `CaptchaSolver`, when given one, gets the captcha challenges, and the request is sent again with the solution. |
| `cord-cache` | State rebuilt from gateway events, one store per entity, plus the SQLite message database. |
| `cord-behavior` | `Behavior` trait: transforms message text on the way out (before send) and on the way in (before cache and UI). |
| `cord-state` | What cord remembers on this machine: the login token and the starred conversations (`state.db`, readable by its owner only). |
| `cord-core` | **The only crate a frontend depends on.** `ClientBuilder` wires token source, identity, gateway, REST, cache and behaviors into a `Client`, which exposes cache reads, a stream of `ClientEvent`s (emitted after the cache is updated) and user commands. |

On top of the core:

- `modules/behavior/gpg` (`cord-gpg`): OpenPGP behavior described above.
- `modules/behavior/snippets` (`cord-snippets`): `;name` snippet expansion in outgoing messages.
- `modules/behavior/markdown` (`cord-markdown`): a pure parser for Discord's markdown dialect (`__underline__`, `||spoiler||`, `>>>` quotes…) into an AST that frontends render.
- `modules/captcha/browser` (`cord-captcha-browser`): a `CaptchaSolver` that serves the challenge on a one-off `127.0.0.1` page and opens it in the browser.
- `modules/frontend/tui` (`cord-tui`): the ratatui/crossterm interface.
- `modules/frontend/cli` (`cord-cli`): the one-shot command-line frontend.

Frontends choose which behaviors to register on the `ClientBuilder`.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
