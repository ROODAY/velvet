# Instant sync: prio-push and UnifiedPush

> **Superseded (2026-12-13)** by [`2026-12-13-instant-sync-b-design.md`](2026-12-13-instant-sync-b-design.md) for the phone, deployment and testing parts, and built as release 0.7.0. This one predates accounts; where the two disagree, the newer one wins. Kept for history.

Design, 2026-12-07. Implements item 2 of `handoff-next.md`. Builds on v1 spec §8.2 and §8.3 and `handoff-phase4.md` §1–3, and settles the questions those left open.

## Why

The phone syncs when the app opens and about every 15 minutes in the background (WorkManager). The web syncs every 60 s while it's open. So a task or reminder added on the web or the CLI can reach the phone up to 15 minutes late, and a reminder set on the web for "in 5 minutes" can be missed.

**Goal:** a change made anywhere shows up on the phone within seconds, even while the app is in the background. A reminder set on the web then fires on the phone on time.

## Goals

1. **prio-push**, a small Rust service in this repo (`crates/prio-push`):
   - It's a pass-through proxy in front of `taskchampion-sync-server`.
   - After a successful upload, it sends a content-free "sync now" to the account's other registered devices.
2. **The phone** registers a UnifiedPush endpoint with prio-push. When a push arrives, it runs the same sync-then-replan path as the 15-minute worker.
3. **Deployment:** prio-push and ntfy are added to the self-hosting compose file, and to the owner's deployment as a PR in their compose repo.
4. **The 15-minute worker stays** as the fallback.

## Non-goals

- **FCM and iOS (APNs).** The owner has no need for them, and iOS is deferred. The design leaves room for FCM: `transport` is a field.
- **Push to the web.** The web keeps syncing on focus and every 60 s. (A live server-sent-events channel from prio-push would make phone-to-web instant too. That's a possible follow-up, not part of this.)
- **Any content in pushes.** A push says only "sync now", never what changed.

## How it works

### Device id in the sync URL (settles "how prio-push knows the sender")

TaskChampion's HTTP client builds every request as `<base URL>/v1/client/...`, and it keeps the base URL's path. It adds a trailing slash, then uses `Url::join` (checked in taskchampion 3.2.0, `server/sync/mod.rs`). So a device with push turned on syncs through:

```
https://<host>/sync/d/<device-id>/v1/client/add-version/<parent>
```

prio-push removes `/d/<device-id>` and forwards the rest. Nothing in TaskChampion changes, and no extra header is needed. A device without push keeps the plain URL. prio-push forwards those requests untouched; it just can't exclude that sender from the pushes.

- The key keeps the plain URL. Only the per-device sync configuration adds the `/d/<id>` part, so keys stay shareable.
- **The device id** is a random UUID made once per install and kept in settings. It's not secret.

### Detecting an upload

The only request that changes an account is `POST …/v1/client/add-version/<parent>`. A `200` response means a new version was stored; `409` is a conflict, which the client retries after pulling. The client id is in the request's `X-Client-Id` header. Snapshots (`add-snapshot`) don't count, because they add no new data.

So after a `200` from add-version, prio-push queues "sync now" for every device registered under that `X-Client-Id`, **except** the one named in the URL.

### Registration

`POST /sync/push/register`, with JSON `{ "device": "<uuid>", "transport": "unifiedpush", "endpoint": "<url>" }` and the header `X-Client-Id: <client id>`.

- **Checking the client id.** prio-push first asks the sync server `GET /v1/client/get-child-version/00000000-0000-0000-0000-000000000000` with that `X-Client-Id`.
  - If the server answers `403`, the client isn't on its `--allow-client-id` list, and registration is refused with `403`. This check was read in taskchampion-sync-server 0.7.1, `api/mod.rs`.
  - With `--no-create-clients` and no allow list, an unknown client and an empty account both answer `404`, so they can't be told apart. In that setup, registration is accepted. That's acceptable: a registration can't read or change anything.
- **Storage.** Registrations live in prio-push's own SQLite database: one row per `(client id, device)`, upserted, with `endpoint`, `transport` and `updated_at`.
- `DELETE /sync/push/register` with the same body removes a row. The app calls it when sync is turned off on that device.
- **Who can register.** Anyone who knows a client id can register an endpoint for it. The client id is part of the secret key, and a push carries no content. So the worst case is that someone holding a key learns when that account syncs, which a key holder could learn anyway.

### Sending

**UnifiedPush:** an HTTP `POST` to the device's endpoint (on the device's distributor, such as ntfy), with a tiny fixed body (`{"t":"sync"}`).

**Coalescing:** at most one push per device every 5 s. Pushes that arrive inside the window are merged into one, sent when it ends.

**Dead endpoints:**
- a `404` or `410` from the endpoint deletes the registration;
- other errors are retried with backoff (3 tries) and then dropped;
- a registration not refreshed for 30 days is deleted. The app re-registers on every start and after every endpoint change.

**Limits:**
- at most 20 devices per client id (the oldest is dropped);
- request bodies capped at 4 KiB;
- endpoints must be `https://` URLs (or `http://` only when an explicit dev flag is set).

### prio-push itself

- A Rust binary (`crates/prio-push`) built on tokio, hyper/axum and reqwest, with rusqlite. Its image `ghcr.io/rooday/prio-push` is published by CI on release tags, like `prio-web`.
- **Config by env:**
  - `LISTEN`, default `0.0.0.0:8080`;
  - `UPSTREAM`, the sync server, for example `http://prio-sync:8080`;
  - `DATA_DIR` for the SQLite file;
  - `ALLOW_HTTP_ENDPOINTS`, for dev only.
- **Health:** `/healthz`.
- **Logs:** never log keys, bodies or endpoints in full. Client ids appear only as a short hash.
- **A transparent proxy for everything else:**
  - request bodies are streamed;
  - sizes are capped the way the sync server caps them;
  - the `X-*` headers the protocol uses pass through both ways.
  - If prio-push is down, sync is down. Its code is small and tested for exactly that reason.

### The phone

- **Package:** the UnifiedPush Flutter plugin (pub.dev `unifiedpush`; check the current version and its Android requirements when building).
- **Distributor:** the user's distributor app. For the owner that's the ntfy Android app pointed at their ntfy server.
- **Settings → Sync** gets an "Instant sync" row:
  - its states: Off, Needs a distributor, On (via <distributor>);
  - choosing a distributor when there are several;
  - a short explanation, plus a link to install ntfy when there's none.
  - Turning it on registers with the distributor, then with prio-push. Turning it off, or turning sync off, unregisters both.
- **On a push:** run `BackgroundContext`'s sync-then-replan (`lib/src/background/background.dart`), the same code as the worker, and bounded the same way. If the app is in the foreground, just call the sync controller's sync.
- **Sync URL:** once registered, the device syncs through `<key url>/d/<device-id>`. If registration fails, it keeps the plain URL.
- **Detecting prio-push:** registration returns `404` from a plain sync server. The app then shows "This server doesn't support instant sync" and stays on the plain URL.

### Deployment

- **Self-hosting compose** (in this repo, once `docs/self-hosting.md` exists):
  - Caddy sends `/sync/*` to prio-push instead of the sync server.
  - prio-push forwards to the sync server.
  - ntfy is an **optional** service: a self-hoster can use the public ntfy.sh, which is safe because pushes carry no content.
- **The owner's deployment:** a PR in their compose repo.
  - prio-push takes over the `prio-sync` router and forwards to `prio-sync`;
  - ntfy gets its own service and tailnet hostname;
  - the owner merges it and sets any `.env` values.
  - It can go together with the planned move to `prio.ts.rooday.com`.

## Testing

- **prio-push** unit and integration tests, against a real `taskchampion-sync-server` and a fake UnifiedPush endpoint:
  - the proxy is transparent, so `prio-core`'s whole sync test suite runs through it;
  - add-version `200` pushes to the others and not the sender;
  - `409` and snapshots don't push;
  - registration is refused for a client the server refuses;
  - coalescing, dead-endpoint removal, limits, and no secrets in logs.
- **Phone:** unit tests for the settings states and the URL rewrite. On the emulator, a new `tool/e2e.sh` scenario:
  - start prio-push and a local ntfy (Docker in WSL locally; a service container in CI);
  - register;
  - put the app in the background;
  - make an edit with the CLI;
  - assert the phone synced within 10 s.
- **Owner's Pixel:** an edit on the web appears on the phone within seconds with the app in the background, and a reminder set on the web for 2 minutes ahead fires on time.

## Approaches considered

1. **A pass-through proxy that knows the protocol, with the device id in the URL** (chosen). It's small, needs no changes to TaskChampion or the sync server, and works with the official server image.
2. **A TaskChampion fork or wrapper that adds an `X-Prio-Device` header** (the spec's original idea). Same result, but it means keeping a custom HTTP layer in step with TaskChampion. The URL path does the job with no fork.
3. **Polling the sync server for new versions and pushing on change**, with no proxy. It needs no change to the sync path, but it costs constant polling per account, reacts slower, and still needs per-device registration. Rejected.

## Decisions for the owner

1. **Where ntfy runs.**
   - **Recommended:** self-hosted ntfy on the tailnet, next to prio-push. Your phone already needs Tailscale to sync with a tailnet-only server, so a public push service adds nothing for you, and self-hosting keeps the timing of your syncs private.
   - **Alternative:** the public ntfy.sh, which needs no new service.
2. **Your phone setup:** install the ntfy Android app from F-Droid or Play, and point it at your ntfy server.
3. **Your compose repo:** a PR adds prio-push and ntfy (and the `prio.ts.rooday.com` move, if done together). You merge it and set any `.env` values.
