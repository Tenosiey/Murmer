# Security model

Identity, encryption, upload authentication and rate limiting — what each
guarantees, and where the guarantee stops. Authorization (roles, permissions,
private channels, moderation policy) is [`permissions.md`](permissions.md).

Before changing anything in here, read
[`../agents/skills/crypto-changes.md`](../agents/skills/crypto-changes.md).

## Identity

Authentication is an Ed25519 signature over a challenge the server issues
per connection. The server binds an account name to the **first key that
claims it**, permanently.

That single key does more than log you in:

- it authenticates on *every* server, not just one;
- it derives (via ed2curve) the X25519 keys DMs are encrypted to;
- it wraps the per-channel keys of end-to-end encrypted channels;
- it signs the `presence` proof that opens the `/upload` session.

So losing it loses every account at once, plus the ability to read a single
DM ever received. **That is why the key is backed up, not merely stored.**

`murmer_client/src/lib/identity.ts` exports it two ways from the same 32-byte
seed:

- a **passphrase-encrypted recovery file** — PBKDF2-SHA256 over Web Crypto,
  then NaCl secretbox — which also carries the account name;
- a **24-word BIP39 phrase**, whose checksum catches a mistyped word before
  it restores a *valid but different* identity.

An Ed25519 secret key is `seed || publicKey`, which is why `seedOf` can
export identities created before any of this existed: the storage format
never changed. Restoring replaces the key every store and connection was
built around, so it confirms and then reloads.

Nothing in `identity.ts` may reach for `localStorage` or a store. The formats
are a promise to anyone holding an old backup, and `identity.test.ts`
deliberately rebuilds the file from its *documented description* rather than
from the exporter, so a drift in either one fails the suite.

Key pairs live in `localStorage`. That is acceptable for the prototype;
evaluate more secure storage before calling this production-ready.

### Post-quantum keys

Every public-key algorithm Murmer itself uses rests on Curve25519: the
Ed25519 identity and the X25519 keys DMs and channel-key wraps are sealed
to. Those ciphertexts and every public key sit in the database, so a copy
taken today is enough to read them once Curve25519 falls, to a quantum
computer or otherwise. Moving the sealing to post-quantum keys is how that
window closes; until it has, the README tells operators so.

The first step is a key bundle each client publishes in its `presence`
(`murmer_client/src/lib/pq-keys.ts`): an X-Wing key (ML-KEM-768 + X25519)
for sealing, and an ML-DSA-65 key that is to become the post-quantum
identity. Three decisions carry it:

- **Derived from the seed**, with HKDF and a per-purpose label, so the
  recovery file and the BIP39 phrase restore these keys without a format
  change. A broken Ed25519 key yields its scalar, a hash of the seed, not
  the seed, so the derived keys outlive it.
- **Signed by both keys.** The Ed25519 signature ties the bundle to the
  account, the ML-DSA one proves the key is held. The server checks both
  (`security::verify_pq_keys`, ML-DSA through aws-lc-rs); a bundle that
  fails is dropped without refusing the login. Clients check both too
  (`verifyPqKeys`) against the identity key they pinned, which is what pins
  the bundle: a server cannot hand out its own without swapping the
  identity key too. The ML-DSA key has to be bound this way *while* Ed25519
  still holds; afterwards anyone could bind one for anyone.
- **Hybrid.** X-Wing stays secure while either half does; the lattice
  schemes are young enough to hedge.

`get-user-key` answers with the bundle as `pqKeys`, and so does every
member entry of `channel-keys`. Channel-key wraps seal to it (see
[Encrypted channels](#post-quantum-wraps)), and so do DMs (see
[Direct messages](#direct-messages)).

**The bundle is bound like the name: first one wins.** From then on every
`presence` of that account must also carry `pqSignature`, an ML-DSA-65
signature over the same `presence:<challenge>` by the bound key
(`verify_pq_proof` in `auth.rs`), or it is refused with
`invalid-pq-signature`. That is what the binding is for: Ed25519 alone
would admit whoever breaks it, and a replaceable bundle would let them bind
an ML-DSA key of their own. An account that never sent a bundle still logs
in with Ed25519 alone, so this protects members from the moment their
first post-quantum client connected, not before. An outdated client of an
account that has bound keys can no longer log in to that server; restoring
the identity from its backup brings the same keys back. `unbind-name`
releases the bundle with the name.

### Replay protection

Every connection is greeted with `{"type":"auth-challenge","challenge":…}`,
32 random bytes, and `presence` signs `presence:<challenge>`. The challenge
is what binds the proof to one server and one socket.

The key being the account on every server is why that matters. The proof
used to sign only a timestamp, so the operator of any server a user visited
— or anyone reading its traffic — could replay a fresh proof against another
server within the freshness window and log in there as them. A proof over a
value only this server issued, on this socket, is worthless anywhere else.

The ceiling: a malicious server could still *relay* another server's live
challenge to a visiting client and forward the signature. Closing that
needs the client to sign which server it believes it is talking to, and the
server to check that against an address it knows to be its own — which
behind a reverse proxy it does not reliably know.

### Before authentication

Every socket is subscribed to the server-wide broadcast and to the default
channel the moment it connects, before anyone knows who it is. On a
password-protected server the socket loop therefore delivers nothing until
`presence` succeeds — the subscription is not the gate, and a connection that
simply never authenticated used to read every public message live. For the
same reason channel frames are filtered by visibility as they are delivered,
not only at `join`: the default channel can be private, and access to a
channel can be revoked while somebody sits in it.

Every presence must prove a key, on an open server too. A keyless one used
to take any name nobody had bound yet; once the real owner bound it, both
sockets ran as that name and the keyless one acted with the owner's roles,
out of reach of mute and ban, which resolve a key. The proof comes before
the password is compared, so a right and a wrong password are answered
alike: anything else is an oracle outside the authentication rate limit.

A socket that has not authenticated within `AUTH_TIMEOUT` (10 s) is closed.
There is no per-IP cap on connections, so idle sockets were otherwise a
cheap way to run the server out of file descriptors.

## Direct messages

DMs are end-to-end encrypted with NaCl `box` over the X25519 keys derived
from both users' Ed25519 identity keys (`murmer_client/src/lib/dm-crypto.ts`).

The server only validates, stores and relays `nonce`/`ciphertext` pairs
(`validate_sealed_payload`: base64, 24-byte nonce, bounded size) and stores
the frame verbatim. **It must never gain a plaintext DM path.** Clients fetch
a peer's key with the `get-user-key` frame, answered from the `user_keys`
binding; users without a binding — bots, for instance — cannot receive DMs.

When the peer published post-quantum keys, a DM is **layered** and sent
with `v: 2` (`encryptDmLayered`). The text is sealed under a fresh message
key, which is wrapped under secrets encapsulated to both parties' X-Wing
keys, the sender's own included so they can re-read it, and all of that
goes into the same box. The box keeps authenticating the sender; the inner
layer is what a future break of X25519 meets in a database copy. The sealed
text also names both identity keys, checked on open, so the server can no
longer relay someone's own message back to them as the peer's. It does not
stop a replay or a reorder of genuine messages. The server keeps `v` with
the frame, allows a layered DM the extra ~2.4 KB, and refuses any other
`v`. A DM to a peer without keys stays classical, and so does everything
sent before: those stay readable to anyone holding the database once X25519
falls. A server that withholds a peer's bundle keeps their DMs classical;
it is the key directory either way.

Only the sender can edit or delete a DM (`edit-dm`, `delete-dm`). An edit is
a fresh sealed payload through the same validation, so it is no plaintext
path either; a delete removes the single stored row, which is both sides'
copy. There is no moderator override: the server cannot read a DM, so no one
but its author is in a position to judge it. A delete cannot reach a copy the
recipient already saved elsewhere, and the client says so.

A delete, of a DM or of any message, also leaves nothing on disk: the
connection runs with `secure_delete = ON` and the search index with FTS5's
`secure-delete`, so freed pages are zeroed instead of keeping the old bytes
for anyone with a copy of the file. Without them the row vanished from every
query but its text survived in `murmer.db` and its WAL, readable with
`strings` from a backup or a leaked file. The zeroed page lands in the WAL
and reaches the main file at the next checkpoint (every five minutes). A
backup taken before the delete still holds the row; that is out of reach.

That makes the server the key directory, which is trusted **on first contact
only**: `stores/peerKeys.ts` pins each peer's key per server URL, flags a
change, blocks sending until the user explicitly trusts the new key, and
exposes a fingerprint for out-of-band verification. Keep that flow intact
when touching DM code. There is no forward secrecy.

## Encrypted channels

A **private** text channel may additionally be end-to-end encrypted
(`channels.e2ee`, toggled by a manager with `set-channel-e2ee`).

The channel then has one symmetric key per **epoch**, generated on a member's
machine and stored only as per-member `nacl.box` wraps in `channel_keys` —
the server keeps N opaque blobs and can open none of them. Messages carry an
`enc` envelope (`epoch`/`nonce`/`ciphertext`) instead of `text`.

Split of responsibility:

- **Crypto** — `murmer_client/src/lib/channel-crypto.ts`.
- **Policy** — `stores/channelKeys.ts`: open epoch 1, hand the current key to
  a member who lacks it, rotate to a new epoch when a holder is no longer a
  member or a classical wrap can be retired. This is what the tests there pin down, because *a rotation that
  does not happen looks exactly like a working channel*.
- **Storage** — `ws/handlers/channel_keys.rs` and `db/channel_keys.rs`. The
  server is a dumb store plus a member directory: `get-channel-keys` returns
  the wraps addressed to the requester along with the roster and the current
  epoch's holders; `put-channel-keys` files new wraps.

Three rules in `db::insert_channel_keys` carry the security of the whole
feature, and `tests/channel_keys_test.rs` covers them:

1. a write may only open the **next** epoch or extend an existing one;
2. extending requires the author to already hold a wrap at that epoch;
3. an existing wrap is **never** overwritten — otherwise a member could swap
   another member's wrap for one sealed to a key they control.

The handler additionally refuses any wrap addressed to somebody off the
roster, which comes from `channel_members`, the same `can_view_channel` check
that gates reading. Because the server is the key directory here too, clients
reuse `stores/peerKeys.ts` and **refuse to wrap the channel key for a member
whose identity key changed** under the pin, surfacing those members instead.

Keys live in client memory only — the server holds the durable wraps — and
are dropped on `connect`/`disconnect` so they never cross servers. Messages
keep their sealed `enc` envelope after decryption so a key arriving late can
re-open them; `decryptPending` is the "waiting for the key" state,
`decryptFailed` is the final one.

`channelKeys.ts` is deliberately a **leaf module**: the chat store injects
its transport with `setTransport` rather than being imported back, which is
what keeps the rotation policy unit-testable without a WebSocket.

### Post-quantum wraps

A member whose bundle verifies gets a **layered** wrap: the channel key is
sealed with secretbox under a secret encapsulated to their X-Wing key, and
that, behind the X-Wing ciphertext, goes into the usual `nacl.box`
(`wrapChannelKey`). The box stays because it authenticates the member who
wrapped, which is what stops the server from handing anyone a channel key
of its choosing; forging it takes a live break, so classical authentication
holds for now. The inner layer is what a future break of X25519 meets in a
database copy.

A member without a bundle (an older client) still gets the classical wrap,
so the channel keeps working, but one classical wrap exposes the whole
epoch. The server therefore reports, as `classicalHolders`, whose wrap of
the current epoch is classical, read off its size; the handler stores only
the two sizes a wrap comes in. `stores/channelKeys.ts` rotates to a new
epoch as soon as there is one *and* every member's bundle verifies, never
before, or it would wrap the new epoch classically again and rotate on
every frame. Older epochs keep their classical wraps: they are history,
and what was sealed under them stays exposed to that future break.

Wraps go out in batches of 100, the writer's own first, because layered
wraps for a large roster would pass the 256 KB frame limit and a batch is
only accepted as an extension from someone who already holds the epoch.

An operator can withhold a member's bundle and so keep their wraps
classical. That is the same trust the roster already asks of the server,
see below.

### Why private-channel only

A channel `@everyone` can read has every account on its roster, so sealing it
would protect nothing.

### What encryption does not cover

All of this is deliberate, and `README.md` points operators here:

- **The server operator.** This is the limit that matters most. The roster
  a client wraps the channel key to comes from the server
  (`channel_members`), so an operator can add a member, or an account bound
  to a key they hold, and honest clients will hand it the key. Pinning in
  `stores/peerKeys.ts` catches a member whose key *changed*, never a member
  who is *new*. Encrypted channels therefore protect against other members
  and a leaked database, not against whoever runs the server. Closing this
  would take members seeing, or approving, each new wrap — design work, not
  a fix.

- **The operator of a web client.** A browser runs whatever JavaScript the
  page's origin serves on each load, and that code holds the identity key
  and does the decrypting. So a web client served by the server
  (`WEB_CLIENT_DIR`) puts DMs and encrypted channels in the operator's
  reach — a modified bundle can read the key once and send it home — and,
  since the key is the account everywhere, every other server that member
  uses too. The desktop app runs code from the signed release instead, so
  it does not extend that trust. This is why the web client is off unless
  the operator sets it, and why the image ships it root-owned: the server
  process itself cannot rewrite it.

- **Server-side search** — there is no text to index.
- **Bots** — `POST /channels/:id/messages` refuses; a bot has no identity key
  to encrypt with.
- **An uploaded file's size and type.** The client seals the bytes under a
  fresh key that travels inside the message, and the server stores them
  under a key without the filename, but it sees how large the file is and,
  from the extension the upload category is picked by, what kind. It cannot
  see which message carries which file, so only the author's own delete
  takes a sealed message's file with it; see
  [Quota and deletion](#quota-and-deletion).
- **The channel's wiki.** Pages are stored and searched as plaintext; only
  messages are sealed. Sealing them would take the server-side search and
  the revision merge with it, which is a decision still to be made.
- **Link previews** and content-derived stats.
- **The profanity filter and the auto-moderation rules** — the server holds
  no text to mask or match. Doing either would mean handing the server the
  plaintext back, so this is a limit of server-side filtering, not a hole to
  plug. Slow mode and the message length cap still apply.
- **Reply quotes** — the server rebuilds them from stored plaintext, so in an
  encrypted channel it sends `replyTo` with an empty snippet and the client
  supplies the quote from inside the ciphertext.
- **Forwarding**, at either end. A forward into a channel is a copy the
  server makes, and it has neither the plaintext of a sealed message nor a
  key to seal a copy with. Letting the client supply the words under a
  server-stamped attribution instead would be the exact forgery the frame
  exists to prevent, so `prepare_forward` refuses. Forwarding into a **DM**
  works and is client-side for the same reason: the attribution travels
  inside the ciphertext as text, which makes it the sender's claim rather
  than the server's — see [`features.md`](features.md).
- **Polls.** The server keeps the count, so it would have to see every vote
  and the options being voted for. A poll is refused rather than sealed, and
  a poll posted before the channel switched to encryption stops taking votes
  — see [`features.md`](features.md#polls).
- **Forward secrecy within an epoch.**
- **Which groups a message pings.** A group mention's `mentions` field
  travels in plaintext beside the envelope, because the server has to
  authorize it — see [`permissions.md`](permissions.md#group-mentions). It
  reveals that a message pinged `@here` or a role, never what it said.
- **Reminders.** A reminder's note is written by its owner and stored in
  plaintext, like a channel topic — a reminder set on a message in an
  encrypted channel therefore only ever holds what its owner typed, never a
  copy of the message. The client deliberately does not pre-fill it from the
  decrypted text, because a rule that applies only in some channels is one
  somebody eventually forgets.

A **scheduled message** is the exception that proves the shape: it is sealed
by the client at compose time and the server stores the envelope opaquely,
exactly as it stores a live one. It goes out under the epoch that was current
when it was written, which is the same epoch a message sent then would have
used — see [`features.md`](features.md).

`handle_chat` and `handle_edit_message` branch on `channel_is_e2ee` and
**reject** a `text`, `image`, `attachment` or `spoiler` field there rather than
stripping it silently: a client that got this wrong has a bug its user must
hear about.

## Upload authentication

`/upload` rides on the WebSocket's authentication rather than repeating it.

Once `presence` succeeds with a key, the connection's challenge is registered
in `AppState::upload_sessions` with the account it proved, and removed when
the socket closes. `upload::authorize` requires that session as the
`session` field. Banned users are rejected. This is how the server password,
the name binding and the challenge's server binding all carry over to
uploads — a signature the client made by itself could carry none of them.

Three ordering details are the whole point of the design:

- the per-IP `check_upload_rate_limit` runs **before the body is touched**;
- the session is checked **before any file bytes are buffered**, which is
  why it is a multipart field *ahead of* the file;
- credentials stay **out of headers**, because a custom header makes the
  request preflighted and production servers run with CORS disabled.

Clients must therefore build the body with `uploadForm` in
`murmer_client/src/lib/upload.ts`. A hand-rolled `FormData` is rejected.

### File validation

Files are validated by size and an extension safe-list; images are
additionally checked by magic bytes, and sound uploads by
`upload.rs::detect_audio_type`. **Active content (HTML, SVG, scripts) is
never accepted.**

The safe-list is grouped into categories (images, documents, archives, audio,
video) in `murmer_server/src/upload.rs` and mirrored in
`murmer_client/src/lib/chat/constants.ts`. Which categories are accepted and
the per-file size cap are server settings (`MANAGE_SERVER`, Server Dashboard
→ Files & Uploads) persisted in `server_settings` and read by `/upload` on
every request.

Settings can only **narrow** the safe-list: unknown category ids are rejected
on write and dropped on read, so no setting can admit active content. The
client copy is cosmetic (picker `accept`, pre-upload check) but is held to
the server's list by `murmer_client/test/server-mirror.test.ts`, which also
asserts neither copy ever admits active content. See
[`../agents/skills/mirrored-constants.md`](../agents/skills/mirrored-constants.md).

Files are streamed to disk after validating type, size and filename.

### Quota and deletion

Every stored file is recorded in the `uploads` table with its uploader and
size, and `/upload` refuses with `507` once the uploader, or the server as a
whole, would pass its quota (`UPLOAD_QUOTA_USER_MB`, `UPLOAD_QUOTA_TOTAL_MB`
in `README.md`). The rate limit alone bounded only how *fast* the disk could
be filled, never how full.

Deleting a message deletes its file. A trigger on `messages` marks the file
released on **any** delete, so the author's delete, a moderator's, retention,
the Danger Zone purge and reset all take files with them without each having
to remember. `upload::spawn_upload_sweep` then removes released files that
nothing else names: a server-made forward, an avatar, an emoji, a sound, a
role or server icon or a wiki page keeps the file alive. A replaced avatar
or server icon and a removed emoji or sound are released the same way and
never deleted on the spot — any member can point their avatar at any stored
image, so one dropped reference proves nothing about the others. Two gaps
are deliberate:

- a file in an **encrypted** message is released only when its author
  deletes it: their client names the files in `delete-message`, and the
  server releases those of them the author uploaded. Any other delete of a
  sealed message leaves its file, because the server cannot see which file
  it carries. A DM carries no upload of its own;
- a file that was uploaded but never posted is kept, and counts against its
  uploader's quota. Sweeping unposted files would also sweep every file in a
  sealed message, for the same reason.

A copy a user forwarded into a DM points at the original upload, so it stops
loading once the original message is deleted. That is what deleting means.

### Serving files back

`/files` answers from the app's own origin, so the safe-list is not allowed
to be the only thing between an upload and script execution there. Every
response carries `Content-Security-Policy: sandbox` — a file that somehow
rendered as a document would get an opaque origin and no scripts — and
anything that is not an image, audio or video is sent with
`Content-Disposition: attachment`.

`/files` itself is unauthenticated, password or not, and serves files shared
in private and encrypted channels too. What keeps them private is the key:
`upload` puts 128 random bits into every one, so knowing that a file was
posted, and when, is not enough to fetch it. That second header is also what makes an
attachment download at all: the client marks the link `download`, but
browsers ignore that attribute across origins, and the desktop app is always
on a different origin than the server.

## Voice through the SFU

In a mesh channel the server never sees media: DTLS-SRTP runs between the
peers. A channel on the server's SFU (`murmer_server/src/sfu/`,
[`voice.md`](voice.md#through-the-server-sfu)) is different, and the
difference is the point of this section:

- **The server decrypts media in SFU mode.** DTLS-SRTP terminates at the
  SFU, so an operator *can* record a large call, its cameras and its screen
  shares. That is why the SFU is off unless the operator sets
  `SFU_PUBLIC_IP`, and why the voice panel shows a "Via server" badge
  whenever it is in use: someone who chose a self-hosted mesh for privacy
  should be able to see when they do not have it.
- **The mesh trades the server's view for every peer's address.** Each
  member of a mesh call learns every other member's IP. A member who would
  rather trust the operator than the other callers turns on "Always via
  server", which moves any call they join onto the SFU; `SFU_ONLY` does the
  same for every call. The server makes the switch; on a server without an
  SFU there is nothing to switch to, so the client asks before joining peer
  to peer instead.
- **End-to-end encryption through the SFU is not built.** Encoded
  transforms (SFrame) could hide media from the server, but whether
  WebView2, WebKitGTK and WKWebView all support `RTCRtpScriptTransform` has
  not been checked.
- **Talk is enforced there.** The SFU forwards a member's audio only while
  they have Talk in the channel and are not server-muted, and their video
  only while their camera is announced. It learns membership from every
  join and leave, so a member who leaves the channel for any reason, a kick
  or ban included, loses their connection at once, whatever their client
  does. A mute re-syncs immediately and again when a timed one ends, and
  so does a role or override edit that takes Talk away (`sync_sfu` in
  `ws/helpers.rs`). On the mesh, Talk remains a hint.
- **Only members get a connection.** An `sfu-offer` is accepted only from a
  member of the channel it names, while that channel is in SFU mode; a
  screen-share offer additionally needs an announced share with both ends
  in the channel.
- **The SFU is an unauthenticated UDP listener**, one port. Each connection
  has its own random ICE credentials, handed out only in an answer over the
  authenticated WebSocket, so a datagram that no connection accepts is
  dropped before any parsing beyond the ICE check (logged at `debug`, so a
  port scan cannot flood the log). str0m parses SRTP and RTCP only for a
  connection that already passed ICE.
- **Any member can push their own channel onto the SFU** with
  `voice-p2p-failed`. The cost is server bandwidth for a call they are in,
  no more than inviting enough people to cross the threshold, so it needs
  no permission bit. Both ends of the failed pair must be in their channel.

## Rate limiting

Authentication and uploads are rate limited per IP, chat per user. Behind a
reverse proxy the socket peer is the proxy, so `security::client_ip` reads
`X-Forwarded-For` — but only from the peers listed in `TRUSTED_PROXIES`.
Anyone can send that header; believing it from a client would hand it a
fresh bucket per request. Left unset behind a proxy, every user shares one
bucket and five failed logins lock the whole server out.

Only failed logins stay in the authentication window. A presence reserves
a slot before it is checked and hands it back once every rejection is
behind it, so successes never count, yet a burst of parallel guesses on
many sockets cannot all slip past the check before any is recorded.

The limits (`MAX_MESSAGES_PER_MINUTE`, `MAX_AUTH_ATTEMPTS_PER_MINUTE`,
`MAX_UPLOADS_PER_MINUTE`, `MAX_FRAMES_PER_SECOND` — documented in
`README.md`)
are read once when the `RateLimiter` is built rather than on every check, so
they take effect at startup.

Underneath those, every connection has a frame budget (`FrameBudget` in
`security.rs`) covering every frame it sends, whatever its type. The message
limit only covers frames that post something; searches, history pages and
reactions still queue on the one database thread, so without the budget a
single client in a loop slowed the server for everyone. It is a token bucket
rather than a window because honest clients are bursty — a reconnect that
rejoins a full voice mesh sends dozens of frames at once — and it is per
connection, not per IP, so a LAN party behind one address does not share it.
A throttled connection gets one `frame-rate-limit` error per run of dropped
frames, not one per frame.

Each limiter map is swept end to end on a timer, and the window for the key
being checked is always pruned on access, so the limit itself stays exact.

All of that time comes from `RateLimiter::clock`, not `Instant::now()`. The
window and the sweep interval are both a minute long, so
`RateLimiter::with_clock(Clock::manual())` plus `Clock::advance` is what lets
`tests/security_limits.rs` reach behaviour a real sleep never could. **A
sweep that silently stopped running would look exactly like a working rate
limiter** — which is why it is worth a test at all.

## Client-side boundaries

- **DOMPurify sanitises Markdown output.** Keep the dependency current.
  `src/lib/markdown.test.ts` guards that boundary and is one of only two
  suites that leave the Node default (`// @vitest-environment jsdom`, because
  DOMPurify needs a DOM). Not happy-dom: it mis-drives DOMPurify's tree walk
  and lets `<script>` through, so the tests would pass on broken output.
- **Avoid `{@html …}`** unless the content is explicitly sanitised.
- **Links in rendered Markdown open outside the app.** A DOMPurify hook in
  `markdown.ts` gives every external link `target="_blank"` and
  `rel="noopener noreferrer"`. Followed in place, a link replaced the app with
  somebody else's page — inside the desktop window, where a copy of the
  backup screen is a convincing way to ask for a recovery phrase.
- **Nothing a member writes makes a reader fetch from a host they chose.**
  Whatever a message embeds, every reader's client loads as it renders, so
  an embed on the poster's own host is a tracking pixel that reports each
  reader's IP address and reading time. Markdown images render as links,
  the DOMPurify config drops every element and attribute that loads a
  resource, a message's `image` and `attachment` are shown only when
  `serverFileUrl` places them under the connected server's `/files/`, and `/link-preview` inlines the
  OpenGraph image as a `data:` URL instead of returning its address. The
  CSP cannot do this job: `img-src` has to allow any server a user adds.
- **A Content-Security-Policy is the second line behind DOMPurify.** The
  desktop shell's is in `tauri.conf.json`; a web client served through
  `WEB_CLIENT_DIR` gets the same policy from `web_client.rs`, held equal by
  `server-mirror.test.ts`. SvelteKit boots each page from an inline script,
  so the server hashes every HTML response as it serves it rather than once
  at startup — a startup hash goes stale when the client is rebuilt under a
  running server, and the symptom is a blank page. A 304 passes untouched:
  its headers replace the cached ones, and a policy computed from its empty
  body would block the cached page's script.
- **Validate server responses before mutating client state.**

## Operational notes

- Admin tokens are compared with constant-time equality.
- Keep CORS disabled in production unless explicitly required.
- Stat recording checks `AppState::stats_enabled` (an in-memory mirror of the
  server-wide toggle) before touching the database, so a server with tracking
  off — the default — runs no query per message. That is a shortcut, not a
  gate: the authoritative double opt-in check stays inside
  `db::record_user_stats`, in the same call that performs the increments.
- Invite links carry their payload — a server-issued invite code, or on a
  hub-built link the server password — in the URL **fragment**, so it never
  reaches a web server's access logs or a `Referer` header. One
  `https://…/invite#…` URL serves both clients: clicking it opens the web
  client's `/invite` route, pasting it into the server hub's address field is
  parsed there (`src/lib/invite.ts`).

## Invite codes

A password-protected server admits a connection on one of three credentials,
tried in that order in `ws/handlers/auth.rs`: the server password, an
invite-granted membership bound to the connecting public key, or a live invite
code. Codes are 12 random bytes, base64url-encoded, and carry an optional
expiry and use limit (`db/invites.rs`).

Three properties are load-bearing, and each exists because the obvious
alternative fails:

- **Membership is checked before the code.** Redemption records the joining
  key in `invite_members`, so a member's reconnect neither spends another use
  nor depends on the invite still existing. Without that, an invite could not
  both be single-use and survive its holder reconnecting.
- **Redemption happens after the name and ban checks, not at the credential
  check.** A presence frame that is going to be rejected must not cost the
  invite one of its uses. The validity check is re-run inside the transaction
  that increments the counter, so two clients racing for the last use cannot
  both be admitted.
- **Membership outlives the invite.** Revoking a code deletes the row, which
  stops future joins; it deliberately does not evict the people who already
  joined through it. Removing one of those is a ban, bound to the same public
  key. The alternative — cascading a revocation into a mass eviction — would
  make revoking a leaked link something an admin hesitates to do, which is the
  opposite of what it is for.

Every rejected redemption answers the same `invalid-invite` error. Telling
"expired" apart from "unknown" would let anyone holding a guess find out
whether it named a real invite; the reason is in the server log instead.
