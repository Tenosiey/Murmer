<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="murmer_client/static/logo/murmer-dark.svg">
    <img src="murmer_client/static/logo/murmer-light.svg" alt="Murmer" width="96" height="96">
  </picture>
</p>

<h1 align="center">Murmer</h1>

Murmer is a self-hostable voice and text chat for small groups: a Rust
WebSocket server with an embedded SQLite database, and one SvelteKit client
that runs both as a Tauri desktop app and, unchanged, in the browser.

<p align="center">
  <img src="docs/screenshots/server-select.png" alt="Server selection screen" width="800">
</p>
<p align="center"><em>Server selection — pick or add a server to connect to.</em></p>

<p align="center">
  <img src="docs/screenshots/chat-channel.png" alt="Chat channel with the sidebar and message list" width="800">
</p>
<p align="center"><em>A text channel with the channel sidebar, message history and member list.</em></p>

<p align="center">
  <img src="docs/screenshots/settings.png" alt="Settings menu" width="800">
</p>
<p align="center"><em>The settings menu.</em></p>

## Features

- **Text chat** with Markdown, replies and threads, edits, pins, reactions,
  polls, forwarding, `@` mentions with a mentions inbox, search with `from:`,
  `in:`, `has:file` and date filters, link previews, file and image
  sharing, slash commands, `/tts`, reminders and scheduled messages
- **Voice** over peer-to-peer WebRTC, or through the server's optional SFU
  for large channels, with RNNoise noise suppression,
  voice activation or push-to-talk, camera video, screen sharing (several
  at once, each in its own window), breakout rooms, a soundboard and
  direct calls from a DM
- **[End-to-end encryption](#privacy-at-a-glance)** for direct messages
  and, optionally, for private text channels: the server only ever stores
  ciphertext there
- **Roles and permissions** with private channels, per-channel overrides,
  nicknames, moderation (kick, ban, timed mutes, slow mode, profanity filter,
  auto-moderation rules, message reports) and an audit log, all managed from
  the Server Dashboard
- **Per-channel wikis** with revision history and `[[wikilinks]]`
- **Accounts are keys**: Ed25519 identities instead of passwords, with a
  recovery file or 24-word phrase to move them to another machine
- **Invite links** that open the web client or paste into the desktop app
- **A REST API for bots** — [`murmer_server/BOT_API.md`](murmer_server/BOT_API.md)

Opt-in lifetime stats and achievements, user profiles, customizable hotkeys
and per-source volume controls round it out.

## Privacy at a glance

What whoever runs a server can and cannot see. The full model, and why it
is shaped this way, is [`docs/security.md`](docs/security.md).

- **The operator sees** every member's account name and IP address, when
  they are online and which voice channel they are in, and everything in a
  channel that is not encrypted: messages, files and link previews. For DMs
  and encrypted channels it sees who writes to whom, when and how much, but
  not what.
- **Files are encrypted only in encrypted channels**, and even there the
  server sees each file's size and type. A DM carries text only; a file
  forwarded into one is a link to the original upload, which is encrypted
  only if the channel it came from was. Any other file is stored as it was
  uploaded, and anyone holding its link can fetch it.
- **Encrypted channels do not protect against the operator.** The server
  decides who is on a channel's roster, so an operator can add an account
  holding a key they own and members' clients will hand it the channel key.
- **Peer-to-peer voice shows your IP address to everyone in the call.**
  Voice, camera and screen sharing connect each pair of members directly,
  and the STUN server (Google's unless the operator sets `STUN_SERVERS`)
  learns it too. A call marked "Via server" runs through the server's SFU
  instead: members connect only to the server, which can see and hear the
  media. Turn on **Always via server** in the voice settings to put every
  call you join on the SFU (the whole call moves, so nobody in it learns
  your address); the client warns before joining on a server without an
  SFU. An operator can enforce it for everyone with `SFU_ONLY`.
- **Older DMs and encrypted messages rest on elliptic curves.** Their keys
  are X25519, which a large enough quantum computer, or a weakness found
  with other means, would break; anyone holding a copy of the database then
  could read them. DMs and encrypted channels are sealed post-quantum once
  both sides, or every member, run a current client, but what was sent
  before stays exposed. Treat backups of `murmer.db` accordingly.
- **In the web client the operator serves the code that holds your key.**
  A browser runs whatever JavaScript the server hands it on each load, so a
  modified web client could read your DMs and encrypted channels, on every
  server that key is your account on. The desktop app runs code from the
  signed release and does not ask that trust of you.

## Quick start

You need Docker, [Rust](https://www.rust-lang.org/tools/install) (the
toolchain is pinned by `rust-toolchain.toml`) and [Bun](https://bun.sh) 1.x.

```bash
cp .env.example .env        # replace the change-me SERVER_PASSWORD
docker compose up --build   # server on http://localhost:3001, WebSocket at /ws
```

```bash
cd murmer_client
bun install
bun run tauri dev           # desktop app with a development build of the UI
```

Add `localhost:3001` as a server in the app and you are in.

## Configuration

The server reads these environment variables, and also a `.env` file:
`docker compose` reads it from the repository root, `cargo run` from
`murmer_server/` or any parent. Start from `.env.example`. Under Docker,
`DATABASE_PATH` and `UPLOAD_DIR` are set in `docker-compose.yml` instead,
since they name paths inside the container.

`docker-compose.yml` is production-shaped: `SERVER_PASSWORD` is required, CORS
is off and the port is published on loopback only, for a TLS reverse proxy.
`docker-compose.override.yml` relaxes this for development (CORS for
`tauri dev`, port open to the network) and is merged in automatically; delete
it on a public server.

| Variable | Required | Description |
|----------|----------|-------------|
| `DATABASE_PATH` | No | Path to the SQLite database file (defaults to `murmer.db`) |
| `UPLOAD_DIR` | No | Directory for stored uploads (defaults to `uploads/`) |
| `SERVER_PASSWORD` | No | Shared secret required during presence/auth. The server refuses to start while it begins with `change-me`, the `.env.example` placeholder; the same goes for `ADMIN_TOKEN` |
| `ADMIN_TOKEN` | No | Enables the administrative `/role` endpoint, which can grant any role including Owner, and the bot management API. At least 32 characters or the server refuses to start; generate one with `openssl rand -hex 32`. After 10 wrong tokens in a minute every admin request is refused until the minute passes |
| `BIND_ADDRESS` | No | Override the socket address (defaults to `0.0.0.0:3001`) |
| `CORS_ALLOW_ORIGINS` | No | Comma-separated allowed origins (omit in production) |
| `WEB_CLIENT_DIR` | No | Directory with the built web client to serve at `/` (see [Web client](#web-client)) |
| `MAX_MESSAGES_PER_MINUTE` | No | Per-user message rate limit (default: 30) |
| `MAX_AUTH_ATTEMPTS_PER_MINUTE` | No | Failed logins one IP may make per minute before further logins from it are refused (default: 5); successful logins do not count |
| `MAX_UPLOADS_PER_MINUTE` | No | Per-IP file upload rate limit (default: 20) |
| `MAX_PREVIEWS_PER_MINUTE` | No | Per-IP limit on link previews the server fetches (default: 30); cached previews do not count |
| `UPLOAD_QUOTA_USER_MB` | No | Megabytes of uploads one user may keep stored (default: 1024, `0` for no limit) |
| `UPLOAD_QUOTA_TOTAL_MB` | No | Megabytes of uploads the whole server may keep stored (default: 20480, `0` for no limit). A file is deleted a few minutes after the last unencrypted message carrying it is |
| `TRUSTED_PROXIES` | Behind a reverse proxy | Comma-separated addresses or CIDR ranges of your reverse proxies, as the server sees them. With the shipped `docker-compose.yml` and a proxy on the host, use `172.16.0.0/12`: the server sees the Docker bridge gateway, not `127.0.0.1`. Use `127.0.0.1` only when the server runs directly on the host (`cargo run`). Only requests from these may set the client IP through `X-Forwarded-For`; a wrong value is silently ignored and every user behind the proxy then shares one per-IP rate limit, so a few failed logins lock everyone out |
| `MAX_FRAMES_PER_SECOND` | No | Sustained WebSocket frames one connection may send per second, with ten seconds' worth allowed in a burst (default: 20, `0` for no limit) |
| `STUN_SERVERS` | No | Comma-separated `stun:`/`stuns:` URLs clients use to set up voice and screen share (defaults to `stun:stun.l.google.com:19302`; set it empty to contact no STUN server, which limits calls to peers on the same network) |
| `MAX_VOICE_CHANNEL_USERS` | No | People allowed in one voice channel (default: 10, `0` for no limit). A channel's own user limit can only lower this |
| `SFU_PUBLIC_IP` | No | Public address of this server. Setting it turns on the built-in SFU: once a voice channel reaches `SFU_THRESHOLD` people, its voice, camera video and screen shares go through the server instead of between every pair of members, so nobody uploads their microphone to everyone. A channel where two members cannot connect directly (for example both behind strict NATs) moves to the SFU too, whatever its size. While a channel is on the SFU the server can see its media, and members see a "Via server" badge. Unset keeps every channel peer-to-peer. Needs `MAX_VOICE_CHANNEL_USERS` above `0`, and a real interface address even for local testing: browsers will not connect to `127.0.0.1` |
| `SFU_UDP_PORT` | No | The one UDP port the SFU uses for all media (default: 3479); open it in your firewall and, under Docker, publish it as `udp` |
| `SFU_THRESHOLD` | No | People in a voice channel at which it moves to the SFU (default: 7, at least 2). It moves back at `SFU_RETURN_THRESHOLD` |
| `SFU_RETURN_THRESHOLD` | No | People in an SFU channel at which it moves back to peer-to-peer (default: three below `SFU_THRESHOLD`, must be below it). The gap stops a channel at the threshold from switching back and forth whenever someone reconnects |
| `SFU_ONLY` | No | `true` sends every call through the SFU whatever its size, so no member ever learns another's IP address; members see the "Always via server" setting locked on. Overrides both thresholds and needs `SFU_PUBLIC_IP` (default: `false`) |
| `MESSAGE_RETENTION_DAYS` | No | Delete channel messages, with their reactions and pins, once they are this many days old; checked hourly. DMs are kept. Unset or `0` keeps everything |

Every capability, channel and wiki management included, is gated by roles
whether or not `ADMIN_TOKEN` is set, so a new server needs its first Owner
assigned (below) before anyone can create channels.

## Running a server

**Without a checkout**, every release also publishes the server as an image,
tagged with its version and `latest`:

```bash
docker pull ghcr.io/tenosiey/murmer-server:latest
```

In `docker-compose.yml`, swap `build:` for the commented `image:` line to use
it. Pin a version tag rather than `latest` to upgrade on your own schedule;
the server's version should match the desktop app's. A member whose app differs
is told on connecting which side needs the update.

**The first Owner** has to be assigned from the server, because nobody can
grant roles yet. Copy your public key from the client settings, then:

```bash
docker exec <server-container> murmer_server set-role <public_key> Owner
```

The role is created if it does not exist; an optional hex colour can follow
as a third argument. From then on, roles are managed in the client's Server
Dashboard. With `ADMIN_TOKEN` set, `POST /role` does the same over HTTP for
scripts.

**A lost key** cannot reclaim its name: a name binds permanently to the first
key that uses it, so nobody can impersonate an offline user. Release it so the
new key can claim it:

```bash
docker exec <server-container> murmer_server unbind-name <user_name>
```

**Backups.** Take one while the server runs with SQLite's online backup,
which gives a consistent snapshot even mid-write, then copy it out:

```bash
docker compose exec server sqlite3 /app/data/murmer.db ".backup /app/data/backup.db"
docker compose cp server:/app/data/backup.db ./murmer-backup.db
```

Back up the `uploads` volume alongside it; the database only references
those files. Copying `murmer.db` by hand is safe only from a stopped server:
recent writes sit in `murmer.db-wal` until the server folds them in, which it
does every five minutes and on a clean shutdown.

Deleted messages and DMs are wiped from the database file, not just hidden.
A database created before secure deletion shipped still holds what was
deleted before the upgrade in its free pages; run `VACUUM` once, with the
server stopped, to rewrite the file without them: `sqlite3 murmer.db VACUUM`.

**Monitoring.** Point an uptime monitor such as Uptime Kuma at
`GET /health` (an HTTP(s) monitor on `https://your-host/health`, or
`http://<server>:3001/health` from the same network). It answers `200 ok`
only after a query round-trips through the database, and `503` when the
database stops answering — which a monitor on the bare port would miss. It
returns no data and needs no authentication. The Docker image's health check
uses the same endpoint.

**Invites.** Hand out invite codes minted in Server Dashboard → **Invites**:
they carry a lifetime and a use limit and can be revoked without changing
`SERVER_PASSWORD`. Revoking stops future joins; someone who already joined is
removed with a ban. The hub's **Copy invite link** instead embeds the saved
password and stays valid until the password changes. Either way the details
sit in the URL fragment, which never reaches a web server's logs — but the
link is still a credential.

**TLS.** Let the reverse proxy negotiate the hybrid post-quantum key
exchange `X25519MLKEM768`, so traffic recorded today cannot be decrypted
later. Caddy 2.10 or newer does it by default, and so does nginx built
against OpenSSL 3.5 or newer, unless an `ssl_ecdh_curve` line restricts the
groups; remove it or list `X25519MLKEM768` first. Chrome and Firefox show
the negotiated group under DevTools → Security. Voice is outside the
proxy's reach: the peers, or the SFU, negotiate it themselves.

**Encrypted channels** are a per-channel choice with real trade-offs: no
server-side search, no bot posting, no forwarding, polls, link previews or
moderation filters, and the server still sees each file's size and type.
They protect against other members and a leaked database, **not against
whoever runs the server**: the operator decides who is on a channel's roster
and can add a member holding their own key. The full list is in
[`docs/security.md`](docs/security.md#what-encryption-does-not-cover).

## Web client

The same build runs in a browser. Everything works except OS-wide hotkeys,
launch on login and the built-in updater. It is off by default; the simplest
deployment is to let the Murmer server host it. The server image already
carries it, so under Docker one line in `.env` turns it on:

```bash
WEB_CLIENT_DIR=/app/web
```

Without Docker, build it and point the server at the output:

```bash
cd murmer_client && bun install && bun run build      # writes build/
WEB_CLIENT_DIR=/path/to/murmer_client/build murmer_server
```

Members then open the server's own address (`https://chat.example.com`) in a
browser; the web client offers that server on first visit. Served that way it
shares an origin with `/ws`, so CORS stays off, invite links copied from the
hub open a working page instead of a blank one, and every page carries the
desktop app's Content-Security-Policy. It still needs HTTPS in front (the
TLS reverse proxy `docker-compose.yml` expects): browsers only allow the
microphone and screen capture in a secure context.

Turning it on is a trust decision for your members: the web client holds
each member's identity key, and whoever serves its JavaScript can change it.
A member who uses it trusts you with their key and their DMs, which the
desktop app does not ask of them; members who would rather not can keep
using the desktop app on the same server. The details are in
[`docs/security.md`](docs/security.md#what-encryption-does-not-cover).

Any other static host works too, as long as it:

- serves **HTTPS** — browsers only allow microphone and screen capture in a
  secure context, and an HTTPS page can only reach `wss://` servers;
- answers unknown paths with `build/200.html` (nginx:
  `try_files $uri $uri.html /200.html;`), so deep links like `/invite#…`
  resolve;
- is named in `CORS_ALLOW_ORIGINS` on every Murmer server it talks to.

## Installing the desktop app

Every [release](https://github.com/Tenosiey/Murmer/releases/latest) carries
a Windows installer and, for Linux, a `.deb` and an AppImage:

- **Windows**: run `Murmer_<version>_x64-setup.exe`.
- **Debian and Ubuntu**: `sudo apt install ./Murmer_<version>_amd64.deb`.
- **Arch and other distributions**: make `Murmer_<version>_amd64.AppImage`
  executable and run it, or build the package in
  [`packaging/aur/`](packaging/aur/PKGBUILD) with `makepkg -si`.

The installer, the `.deb` and the AppImage update themselves in the app; the
Arch package updates through pacman.

## Building the desktop app

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/),
then from `murmer_client/`:

```bash
bun run build && bun run tauri build    # bundles land in src-tauri/target/release/bundle
```

The build signs the updater artifacts, so it needs `TAURI_SIGNING_PRIVATE_KEY`
and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in the environment. Installed apps
check GitHub releases at startup and offer to install a newer one (or on demand
under Settings → Updates); how a release is cut is [`agents/skills/releasing.md`](agents/skills/releasing.md).

## Security

Authentication is an Ed25519 signature over a per-connection server
challenge, joined by an ML-DSA signature once an account has post-quantum
keys bound, uploads ride on that connection, every permission is checked
server-side, and DMs and encrypted channels are opaque to the server. What
that does and does not protect against is [`docs/security.md`](docs/security.md).

Please report security problems by email to the maintainer, not as a public
issue. Everything else goes to <https://github.com/Tenosiey/Murmer/issues>.

## Third-party components

Noise suppression is [RNNoise](https://github.com/xiph/rnnoise) (Xiph.Org,
BSD-3-Clause), shipped as the WebAssembly build from
[shiguredo/rnnoise-wasm](https://github.com/shiguredo/rnnoise-wasm)
(Apache-2.0) and wrapped by
[@sapphi-red/web-noise-suppressor](https://github.com/sapphi-red/web-noise-suppressor)
(MIT).

## Contributing

Start with [`CONTRIBUTING.md`](CONTRIBUTING.md).
