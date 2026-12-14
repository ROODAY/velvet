# Instant sync (B): phone, web and faster sign-out

Design, 2026-12-13. Item B of `handoff-next.md`. It replaces the phone, deployment and testing parts of [`2026-12-07-instant-sync-design.md`](2026-12-07-instant-sync-design.md), which predates accounts (D): prio-push became `crates/prio-server`, registrations are keyed to sessions, and the device id in the URL is no longer needed. Where the two disagree, this one wins. Release 0.7.0.

## Why

Today the phone syncs on open, every 60 s while open and about every 15 minutes in the background (WorkManager). The web syncs on focus and every 60 s while visible. So a change made elsewhere can reach the phone up to 15 minutes late, and a reminder set on the web for "in 5 minutes" can be missed. Signing a device out (revoke, password change, key replacement) reaches it only on its next sync, so a revoked phone looks signed in until then (seen in the owner's migration, 2026-12-13).

**Goal:** a change made anywhere shows up on the phone within seconds, even in the background, and in an open web tab within a second or two. A device that's signed out learns it within seconds.

## Goals

1. **Phone push over UnifiedPush.** When a UnifiedPush distributor (such as ntfy) is installed, Prio uses it automatically: it registers with prio-server, and a push runs the same sync-then-replan as the 15-minute worker. The worker stays as the fallback.
2. **Encrypted pushes.** prio-server sends Web Push messages encrypted per RFC 8291 (`aes128gcm`, RFC 8188) and signed with VAPID (RFC 8292), as the UnifiedPush spec requires ("The message MUST be an encrypted content that follows [RFC8291]", AND_3.1.0). The content is still only "sync now".
3. **A live channel for the web.** While a tab is open, the web's shared worker holds a server-sent-events stream from prio-server and syncs when told to.
4. **Faster sign-out.** Before prio-server revokes a session, it tells that device to sync (push and live channel), so the device sees "signed out" within seconds. The phone also retries once, a few seconds after a sync on resume fails as unreachable.
5. **Deployment.** ntfy as an optional service in `deploy/docker-compose.yml` and `docs/self-hosting.md`; the owner's compose PR adds a self-hosted ntfy on the tailnet and sets `ENDPOINT_HOSTS`.
6. **Version and build in Settings → About** (web and Android).

## Non-goals

- **Google push (FCM) and Apple push (APNs).** Deferred until the app goes to Google Play (owner, 2026-12-13) and until the iOS app. The plan for FCM, for when it comes: the Play build uses UnifiedPush's embedded FCM distributor, whose endpoint is a small gateway the project runs with its Firebase credentials, so prio-server keeps speaking only Web Push and self-hosters' servers can reach Play installs. Nothing here may close that door: `transport` stays a field, and pushes are standard Web Push.
- **Background push to the web** (a service worker with the browser's Web Push). Chrome requires every push to show a notification, so a silent "sync now" isn't possible. The web syncs only while open anyway.
- **Content in pushes.** Never what changed, only "sync now".
- **Pushes from `prio-server admin`** (`disable`, `delete`). It runs as a separate process with no access to the running server's pusher; those devices learn on their next sync, as today.

## Anti-goals

- Sync must never depend on push. With ntfy down, unreachable or uninstalled, everything works as today (resume, 60 s timer, 15-minute worker).
- No push, log line or stream event may carry task data, tokens, endpoints or keys.
- No nagging: a phone without a distributor shows a quiet line in Settings, never a prompt.

## Constraints

- **Dependencies.** The owner approved the `unifiedpush` Flutter plugin (now 6.2.1, which brings `unifiedpush_android` 3.x and Google Tink), `axum`, `tracing` and self-hosted ntfy. prio-server already depends directly on `ring` 0.17, which has ECDH P-256, HKDF-SHA256, AES-128-GCM and ECDSA P-256 signing, so encryption and VAPID need **no new server crate**. Any other new dependency needs the owner's OK.
- **The plugin's known Android build issues** (its readme): Tink duplicate classes (force `tink-android` in Gradle) and `webcrypto` from the Linux side. Pin and fix them in the build; check the plugin's minimum SDK against the app's `minSdk 26`.
- **Schema.** prio-server's database is at schema 4. Push keys need new columns: schema 5, one-way like 4 (`docs/self-hosting.md` gets "Upgrading from 0.6"). No client has ever registered, so existing rows (there should be none) may be dropped.
- **Standing rules** from `handoff-next.md`: worktree under `C:\Users\<you>\Code\worktrees\`, signed commits, push only to `public`, never handle the sync key, no personal details in commits, protect the owner's real tasks (local server and temp dirs in tests; ask before touching the Pixel's app).

## Approaches considered

For the push message (owner chose 1, 2026-12-13):

1. **Encrypt on the server (chosen).** The phone sends its Web Push keys with its registration; prio-server encrypts the fixed message and signs a VAPID token, with `ring`. Follows the UnifiedPush spec, so any distributor works, and it's the format a later FCM gateway needs. Costs schema 5 and about 200 lines of crypto, tested against RFC 8291's example.
2. **Keep the plain `{"t":"sync"}` POST.** No server change. The plugin's docs say an undecryptable message still arrives (`decrypted=false`), but the spec forbids it, and a distributor or plugin update could drop it.
3. **Plain now, encrypt with FCM.** Two migrations and two rounds of phone testing.

For the web channel: **server-sent events** read with `fetch` streaming in the worker (chosen), over WebSockets (more server code, no benefit for one-way "sync now") or long polling (more requests, slower). For sign-out, there's one sensible way: notify before revoking.

## How it works

### prio-server: VAPID key and `info`

- On first start (schema 5), prio-server makes a P-256 key pair for VAPID and stores it in its database. It never changes on its own; a new key would need every device to register again.
- `GET <prefix>/account/api/info` gains `"vapid_public_key": "<base64url uncompressed point>"` and `"push": true`. A client that doesn't see `push: true` doesn't register or open the stream. `push` is always `true` on a 0.7 server (my call); a server whose `ENDPOINT_HOSTS` excludes the phone's distributor refuses the registration, and the phone shows "isn't available".
- The VAPID JWT (`ES256`) has `aud` = the endpoint's origin, `exp` ≤ 12 h ahead (cache one per origin and reuse it until near expiry), and `sub` = `WEB_URL` when set, else no `sub` claim (the builder checks that ntfy accepts a token without one; if not, `sub` falls back to the server's own URL).

### prio-server: registration

`POST <prefix>/push/register` (session bearer, scope `sync`, as today) with:

```json
{ "transport": "unifiedpush", "endpoint": "https://…", "p256dh": "<base64url>", "auth": "<base64url>" }
```

- `p256dh` is the device's P-256 public key (65 bytes uncompressed) and `auth` its 16-byte auth secret, both from the plugin's `PushEndpoint.pubKeySet`. Both are required; a bad length or encoding is `400`.
- Everything else stays: one row per session, upsert, 20 per account, 30-day expiry, `ENDPOINT_HOSTS`, `ALLOW_HTTP_ENDPOINTS`, 4 KiB body cap, `DELETE` to remove.

### prio-server: sending

- The plaintext stays `{"t":"sync"}`; a sign-out notice is the same message (the device finds out by syncing).
- Encryption per RFC 8291 with a fresh ephemeral key and salt per message, record size 4096, one record. Headers: `Content-Encoding: aes128gcm`, `TTL: 3600` (so a phone offline for a while still gets it once back; coalescing makes duplicates harmless), `Urgency: high` for uploads and sign-outs, and `Authorization: vapid t=<jwt>, k=<public key>`.
- Coalescing, retries and dead-endpoint removal stay as built (5 s window, 3 tries, `404`/`410` delete).
- **Tests:** RFC 8291 §5's example (fixed keys and salt) through the encrypt function byte for byte; a round trip through a test decryptor; VAPID JWT verified with `ring`; the existing push tests against a fake endpoint that decrypts.

### prio-server: the live channel

- `GET <prefix>/push/events` with `Authorization: Bearer <session>` (scope `sync`) answers `text/event-stream`. Each event is `event: sync` with empty data. A comment line every 25 s keeps proxies from closing it.
- An upload sends `sync` to every open stream of the account but the uploading session's own (same rule as the push), coalesced per stream like pushes.
- When a session is revoked, its streams get `sync` and are closed.
- Limits, all operator settings (owner, 2026-12-13): `MAX_EVENT_STREAMS_PER_SESSION` (default 10) and `MAX_EVENT_STREAMS_PER_ACCOUNT` (default 200), past which the oldest stream is closed, and `MAX_EVENT_STREAMS` server-wide (default 10,000), past which a new stream gets `503 busy`. `0` turns the live channel off (`info`'s `push` then still covers phone pushes; a client whose stream is refused falls back to the timer). Documented in `deploy/server/README.md` and `docs/self-hosting.md`. Streams live in memory only; a restart drops them and clients reconnect.
- Logs: the session id and account id, never the token.
- **A stream never outlives its session** (my call): besides revoke, it closes when the session expires (token expiry or idle expiry), checked when the stream would send and by a periodic check (once a minute); the sweeper's expiry deletes close streams too.
- **Middleware and shutdown** (my call): the route is exempt from request timeouts; it counts against the rate limits only on (re)connect, with a limit loose enough for the web's backoff; on shutdown every stream is closed first so the server stops promptly.
- **No new crate** (my call): the stream body is built on a `tokio::sync::mpsc` channel with what axum and tokio already provide. If that needs a crate that's only in `Cargo.lock` today (such as `futures-core`), the builder asks the owner first.

### prio-server: notify before revoking

Every path that revokes sessions in the running server first reads the registrations and open streams of the sessions it's about to revoke, revokes them, and then sends those devices one push (straight to the endpoint read before the delete, not through a lookup that would now find nothing) and closes their streams with `sync`. The paths: a device signing itself out (`logout`, `api.rs`), revoking a device or token (`revoke`), a password change (the sessions its body lists in `revoke`), a password reset (`reset_confirm`, all sessions), a key replacement's commit (all but the caller) and account deletion (all). Not `prio-server admin` (non-goal).

### The phone

- **Plugin:** `unifiedpush` (6.2.x). `main(List<String> args)`: with `--unifiedpush-bg`, initialise UnifiedPush and handle the message without `runApp`; the builder checks the plugin's background mechanism on a real device.
- **Automatic use.** On every start in synced mode, when `info` says `push: true`: `tryUseCurrentOrDefaultDistributor()`; if that's false and exactly one distributor is installed, save it; if there are several and none is the default, the Settings row offers a picker. Then `registerApp(vapid: <server key>)`. On `onNewEndpoint`, `POST push/register` with the endpoint and keys. The endpoint and keys are kept in the secure store beside the session token (my call: the `auth` secret is a secret), so the worker can re-register from them. Re-register on every start and from the 15-minute worker at most once a day, so the 30-day expiry never hits a phone that's rarely opened.
- **Turning off:** a switch in the Settings row (stored setting, default on). Off, sign-out, removing the device's data, or going local-only: `DELETE push/register` (best effort) and `UnifiedPush.unregister`.
- **On a message** (`onMessage`, decrypted or not; the content is ignored):
  - app in the foreground: `SyncController.syncNow(reason: 'push')`;
  - otherwise: the worker's path (`BackgroundContext.open`, `replayPendingActions`, `syncIfSynced`, `replan`), bounded the same way, sharing a guard so a push and a worker run don't sync at once in one process.
- **Settings → Sync row "Instant sync":**
  - "On, through <distributor name>" with the switch;
  - "Off" (switch off);
  - "Install a push app such as ntfy for instant sync" with a link (ntfy on F-Droid and Play), when none is installed;
  - "Choose a push app" when several and no default;
  - "Instant sync isn't available right now" after a registration failure (with the 15-minute fallback said in one line); it retries on the next start.
  - Hidden in local-only mode and when the server doesn't offer push.
- **Resume retry:** after a resume sync fails as unreachable, one more try 5 s later (not repeated).

### The web

- After a sync succeeds, the shared worker opens `GET push/events` with `fetch` and the session token, when `info` says `push: true`. On each `sync` event it runs its existing background sync (the same one the 60 s timer runs). The stream is held only while at least one tab is visible (the worker already tracks visibility); hidden tabs keep today's behaviour.
- On a dropped stream: reconnect with backoff (1 s, doubling to 60 s, with jitter). A `401` on (re)connect runs one sync, which shows "signed out" the usual way, and stops reconnecting until the next sign-in.
- The 60 s timer stays. No settings UI on the web.
- CSP: same origin, unchanged. A web app on another origin than its server is already unsupported.

### About: version and build (owner, 2026-12-13)

Settings → About (web and Android) gains, above Source code and Open-source licenses:
- **Version:** the release, e.g. `0.7.0`; on Android with the build number, `0.7.0 (6)`.
- **Build:** the short git commit the app was built from; `dev` for a local build without it.
- **Server:** the server's version from `info` (`0.7.0`), when signed in; nothing in local-only mode.

How (my calls, no new dependency): Android reads `versionName`/`versionCode` from `PackageManager` over a small platform channel (no `package_info_plus`), and the commit from a `--dart-define=PRIO_COMMIT=<sha>` that the release and CI builds pass. The web gets both from Vite `define` constants set at build time (the release version from the workspace's crate version, so there's one number; the commit from the image build's git state). Each is covered by a unit or widget test, and the settings goldens and visual snapshots are updated. This closes plan 1's deferral "The About section has no version line".

### Deployment

- **`deploy/docker-compose.yml` and `docs/self-hosting.md`:** an optional `ntfy` service (official image, pinned), with its own host name in Caddy; `ENDPOINT_HOSTS` set to it, or to `ntfy.sh` for those who use the public one. Caddy and Traefik pass SSE through (check Caddy's flushing for `text/event-stream`). "Upgrading from 0.6" for schema 5.
- **ntfy settings that matter:** anonymous write to `up*` topics when ntfy is closed (`auth-default-access: deny-all` plus `ntfy access '*' 'up*' write-only`); `visitor-subscriber-rate-limiting` so UnifiedPush messages count against the phone, not prio-server's address. The builder checks these against ntfy's current docs.
- **The owner's compose PR** (ROODAY/docker-compose): ntfy on the tailnet (a `*.ts.rooday.com` name behind traefik-ts, data volume under `BASE_DOCKER_VOLUME_PATH`), prio-server 0.7.0 with `ENDPOINT_HOSTS` set to it. The builder checks that the prio-server container can reach that name. The owner installs the ntfy app on the Pixel and points it at that server. Schema 5 is one-way: the runbook backs up `prio-sync` first, before the merge (the host deploys within about 15 minutes of a merge).

## Testing

- **Server:** the crypto tests above; registration with keys (bad keys refused); upload pushes everyone but the sender, encrypted; SSE: an upload reaches other sessions' streams and not the sender's, coalescing, limits, keep-alive; every revoke path pushes and closes the stream of exactly the revoked sessions; no secrets in logs.
- **Web:** Playwright: a second device (the CLI) changes a task and an open tab shows it within 3 s without focus or timer (the e2e `testTick` must not be what moves it); a tab whose session is revoked shows signed out within 3 s; with the stream refused or broken, the 60 s timer still syncs.
- **Phone:** unit tests for the Settings row states, the register/unregister lifecycle and the foreground/background dispatch. Emulator scenario in `tool/e2e.sh`: a local ntfy (Docker in WSL locally; a service container in CI) and the ntfy Android app (APK from its release, pinned by hash) on the emulator; register; send the app to the background; edit with the CLI; assert the phone synced within 10 s; revoke the phone's session from the CLI and assert it shows signed out within 10 s.
- **Owner's Pixel (done means):** with the app in the background, an edit on the web shows up within seconds and a reminder set on the web for 2 minutes ahead fires on time; revoking the Pixel from the web shows it signed out within seconds; an open web tab shows a CLI edit within seconds.

## Left to the builder

- Exact module layout in prio-server (a `webpush` module beside `push.rs` is the obvious place) and how streams are tracked (a per-account map of channels).
- How the shared worker parses the stream, and its reconnect bookkeeping.
- The plugin's background entry details, Gradle fixes, and how the dispatch guard is shared between push and worker runs.
- Release mechanics: versions 0.7.0 (app `0.7.0+6`), release notes, the owner's runbook.
