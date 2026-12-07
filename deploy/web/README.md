# prio-web image

`ghcr.io/prio-app/prio-web`: the built Prio web app (`apps/web/dist`) served by
`nginxinc/nginx-unprivileged` (alpine). It holds only static files, no secrets and no data.

- **Port:** `8080` (runs as an unprivileged user).
- **Environment:** none.
- **Routes:** `/healthz` returns `200 ok`; `/assets/*` is `immutable` for a year; everything else
  falls back to `index.html` (`Cache-Control: no-cache`). `.wasm` is `application/wasm`.
- **Headers on every response:** `Content-Security-Policy` (identical to the meta tag in
  `apps/web/index.html`; CI compares them), `X-Content-Type-Options: nosniff`,
  `Referrer-Policy: no-referrer`. If you change the CSP, change `security-headers.conf` and the meta tag together.
- **Sync server:** not part of this image. The app talks to `<its own origin>/sync`, so the reverse
  proxy routes `/sync` (prefix stripped) to the sync server and everything else here.
- **Tags:** `YYYY.MM.DD-<shortsha>` (UTC date of the commit) and `latest`, pushed from `main` only.

Compose healthcheck:

```yaml
healthcheck:
  test: ["CMD", "wget", "-qO", "/dev/null", "http://127.0.0.1:8080/healthz"]
```

Build locally from the repository root: `docker build -f deploy/web/Dockerfile -t prio-web .`
