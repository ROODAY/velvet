# prio-server image

`ghcr.io/rooday/prio-server`: prio-server (`crates/prio-server`), the instant-sync service. It's a
pass-through proxy in front of `taskchampion-sync-server`. After each successful upload it sends a
content-free "sync now" UnifiedPush message to the account's other registered devices. Design:
`docs/superpowers/specs/2026-12-07-instant-sync-design.md`.

The image is `gcr.io/distroless/cc-debian12:nonroot` with the one binary: no shell, runs as
`nonroot`.

- **Port:** `8080`.
- **Volume:** `/data` holds `prio-server.sqlite3`, the push registrations. Losing it only means
  devices stop getting pushes until they re-register (the app does on every start). A bind
  mount must be writable by uid `65532` (`nonroot`).
- **Environment:**

  | Variable               | Default        | Meaning                                                                                   |
  | ---------------------- | -------------- | ----------------------------------------------------------------------------------------- |
  | `UPSTREAM`             | (required)     | The sync server, e.g. `http://prio-sync:8080`. A path in it is kept.                      |
  | `LISTEN`               | `0.0.0.0:8080` | Address to listen on.                                                                     |
  | `PREFIX`               | empty          | Path the sync routes are mounted under (see below).                                       |
  | `DATA_DIR`             | `/data`        | Directory for the SQLite database. Outside the image the default is `/var/lib/prio-server`. |
  | `ALLOW_HTTP_ENDPOINTS` | `false`        | Accept `http://` push endpoints. Dev only; endpoints must be `https://` otherwise.        |
  | `ENDPOINT_HOSTS`       | any host       | Comma-separated push endpoint hosts allowed to register (see below).                      |
  | `LOG_LEVEL`            | `info`         | `error`, `warn`, `info`, `debug` or `trace`. Other crates log at `warn` and above only.   |

- **Routes** (relative to `PREFIX`):
  - `<PREFIX>/d/<device-uuid>/<rest>` is forwarded to `<UPSTREAM>/<rest>`. A `200` from
    `POST …/v1/client/add-version/<parent>` pushes every device registered under the request's
    `X-Client-Id`, except `<device-uuid>`.
  - `<PREFIX>/<rest>` is forwarded to `<UPSTREAM>/<rest>` as is. An upload here pushes every
    registered device, since the sender is unknown.
  - `POST <PREFIX>/push/register` with header `X-Client-Id: <client id>` and body
    `{"device":"<uuid>","transport":"unifiedpush","endpoint":"https://…"}` adds or refreshes a
    registration: `204`. `DELETE` with the same header and `{"device":"<uuid>"}` removes it: `204`.
    Both answer `403` when the sync server refuses the client id (`--allow-client-id`), `400` for
    bad input, `413` for a body over 4 KiB and `502` when the sync server can't be reached.
  - `/healthz` (always at the root, outside `PREFIX`) returns `200 ok`.
  - Anything outside `PREFIX` is `404`.
- **Pushes:** `POST <endpoint>` with the body `{"t":"sync"}`. At most one per device every 5 s;
  pushes inside the window are merged into one sent when it ends. `404`/`410` from the endpoint
  deletes the registration; other failures are tried 3 times in all (1 s, then 2 s apart) and
  then dropped. Registrations not refreshed for 30 days are deleted; at most 20 per client id (the
  least recently registered is dropped).
- **Logs** never contain client ids (only an 8-hex-digit hash), endpoints or bodies.
- **If prio-server is down, sync is down** for every device that syncs through it.
- **Tags:** as for prio-web: a release tag `vX.Y.Z` publishes `X.Y.Z`, `X.Y` and `latest`; pushes
  to `main` publish `main` and `sha-<short>` only.

## The prefix

The reverse proxy routes the sync path (the web app uses `<origin>/sync`) to prio-server instead of
the sync server. Set `PREFIX` to match what arrives at prio-server:

- the proxy **strips** `/sync` (Caddy `handle_path /sync/*`, Traefik `StripPrefix`): leave
  `PREFIX` empty;
- the proxy **keeps** it (Caddy `handle /sync/*`, a Traefik router without the middleware): set
  `PREFIX=/sync`.

Either way a device with instant sync on uses the sync URL `https://tasks.example.com/sync/d/<device-uuid>`
and registers at `https://tasks.example.com/sync/push/register`.

## Endpoint hosts

By default any `https://` endpoint can be registered, and anyone who knows a client id can register
one, so prio-server will POST `{"t":"sync"}` to a URL of their choosing. On a public deployment, set
`ENDPOINT_HOSTS` to the distributor your devices use: your ntfy host (`ENDPOINT_HOSTS=ntfy.example.com`)
or the public one (`ENDPOINT_HOSTS=ntfy.sh`).

- Entries are comma-separated and match the endpoint's host exactly, ignoring case (the port isn't
  part of it).
- An entry with a leading dot, `.example.com`, allows any subdomain of `example.com` but not
  `example.com` itself; list both to allow both.
- A registration with any other host is refused with `400`.
- Private and tailnet addresses aren't blocked, so an ntfy on a tailnet works (list its hostname or
  address).

## Health check

The image has no shell or curl; the binary checks itself (`/healthz` on the `LISTEN` port):

```yaml
healthcheck:
  test: ["CMD", "/usr/local/bin/prio-server", "healthcheck"]
```

Build locally from the repository root: `docker build -f deploy/server/Dockerfile -t prio-server .`
