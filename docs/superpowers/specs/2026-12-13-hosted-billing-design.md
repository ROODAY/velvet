# Hosted service: readiness and billing

Design, 2026-12-13. Themes T1 (hosted-service readiness) and T2 (billing) from the planning round after 0.5.0 (`handoff-next.md` → "Next: planning"). Builds on accounts ([`2026-12-10-accounts-design.md`](2026-12-10-accounts-design.md)). The owner's answers from the brainstorm are marked *(owner)*; everything else is the designer's call, flagged in "Left to the builder".

## Why

The owner wants to offer Prio as a hosted service for people who don't want to self-host, at $1 a month or $10 a year *(owner)*. Accounts (0.4.0) gave the server something to attach a subscription to. Before the server is opened to public signup it needs the protections plan 1 deferred, and the clients need the fix for local tasks uploaded into a different account. Self-hosting stays first-class: a self-hosted server never asks anyone to pay, and may show a donate link *(owner)*.

## Goals

1. **One plan, two prices:** $1/month or $10/year, no tiers *(owner)*. The server's model stays open to tiers later (a plan column can be added next to the paid-until date in a later schema step), without building them now.
2. **Stripe Managed Payments** as the provider *(owner)*: Stripe is the merchant of record, so it collects and files sales tax and VAT. The owner sells from Washington, USA.
3. **The free trial lives in Stripe** *(owner)*: a new account goes through Stripe Checkout to start it, **with no card** *(owner)*. Prio has no trial logic of its own. The trial length is a Stripe/billing setting, not code.
4. **Lapse policy** *(owner)*, counted from the moment the paid-until date passes, 30 days per stage *(owner)*:
   - day 0–30, **read-only**: devices still receive changes from the server; nothing is uploaded. Edits keep working on each device and wait there.
   - day 30–90, **no sync**: the server refuses all sync. Devices stay signed in.
   - day 90, **synced data deleted**. The account (email, password) is **kept** *(owner)*, so the person can sign in and resubscribe later; their devices still hold their tasks *(owner)*, and the first device to sync uploads them again.
   - an **email at each stage** *(owner)*: when read-only starts, a week before sync stops, when sync stops, a week before deletion, and on deletion. Emails never mention task content (the server can't read it).
   - The durations are operator settings.
5. **Billing is off by default.** Self-hosted servers and the owner's own server never see it. With billing off, the apps show a "Support Prio" link if the operator sets a donate URL *(owner)*.
6. **Everything in the public repo** *(owner)*: billing is part of prio-server (approach A, below). Stripe keys and prices live in the deploy's settings, never in the repo.
7. **Before public signup (T1):** the server's resource and abuse protections, cleanup, and log hygiene that plan 1 deferred; the cross-account upload safeguard on all three clients; third-party license notices.

## Non-goals

- Tiers, quotas, storage limits, team accounts.
- App-store billing (Google Play, Apple). The Android app shows status and links out; it never sells *(owner, after the Play payment-policy discussion)*. Today's APKs ship on GitHub, so Play's rules don't apply yet; if the app goes to Play, revisit (the "Manage subscription" link may need to go).
- The hosted infrastructure itself (AWS or otherwise). Recorded direction *(owner question, designer's answer)*: one small always-on instance (EC2/Lightsail) running the same container, with continuous SQLite backups to S3 (Litestream or similar). Lambda doesn't fit (SQLite on local disk, in-process write locks) without rewriting the storage. Not designed here.
- A billing website of Prio's own. Stripe's hosted Checkout and its customer portal are the billing pages.
- Refunds, invoices, receipts, payment-failure emails: Stripe sends those.
- A trial, coupon or comp system in Prio. Comps (friends, testers) are a 100%-off-forever coupon made in Stripe's dashboard *(owner: "can Stripe handle that?")*.
- Squashing migrations, iOS, B (instant sync), C (scroll).

## Anti-goals

- **Never lose tasks because of billing.** No stage deletes anything on a device. Read-only keeps local edits for upload on renewal. Deletion (day 90) removes only the server's copy, after four emails.
- **No payment-provider script on a Prio page.** The web app holds the encryption key and the decrypted tasks; Stripe's pages are reached by navigation only (accounts spec §"Deployment": billing on its own origin; hosted Checkout satisfies it, see Approaches).
- **Never trust a webhook's body for state.** A forged or replayed webhook must not grant service.
- **No billing behaviour on a server with billing off.** Every check is behind the setting; with it off, today's behaviour is unchanged byte for byte in the API (apart from new optional fields in `info`).
- **The server never learns card details** and never stores more Stripe data than ids and dates.

## Constraints

- prio-server already depends on `reqwest` (rustls) and `ring`: Stripe's API is plain HTTPS with form-encoded bodies, and the webhook signature is HMAC-SHA256. **No new Rust dependency** for Stripe (no `async-stripe`).
- The accounts database has a schema version (`accounts/db.rs` `SCHEMA_VERSION = 3`). Plan 1 adds version 4 and billing version 5; an older server can't open the database afterwards (same rule as 0.5's upgrade: back up first).
- Writes reach the sync storage through the gate's `recheck_write` (`gate.rs`), under `sync_writes`; reads through `gate::session`. Read-only is a refusal in the write path; no sync is a refusal in the gate.
- Emails go through `AppState::send_mail` (`lib.rs`); the hourly sweeper (`lib.rs` `sweep`) is where stage changes are noticed.
- Clients map server refusals to statuses (web `engine/session.ts` and the worker; Android `account/session_sync.dart`; CLI `account_cmd.rs`); the background sync on Android never writes the account.
- Android has no way to open a web link today (no `url_launcher`, no intent code). See "Owner decisions".
- Standing rules: never handle the owner's keys (Stripe's included); test only against fakes, Stripe **test mode**, throwaway accounts and local servers.

## Approaches (decided)

The owner picked **A**.

- **A. Billing inside prio-server, off by default** *(chosen)*. A `billing` module, on when its settings are present: checkout and portal endpoints, the webhook, the lapse stages and their emails. Shares the accounts database and the mailer. One container, one deploy, same shape for self-hosting and hosting. Trade-off: the Stripe key lives in the process that serves sync. Mitigations: a **restricted** Stripe key (only the permissions listed below), the key never logged, the webhook verified and its object re-fetched from Stripe, and key rotation documented.
- **B. A separate billing service** that sets paid-until through a private endpoint on prio-server. Isolates the Stripe key from a sync-path bug, but someone who gets into prio-server already has the account database, password hashes and sessions; the restricted key adds little (customer emails and addresses, cancel). Costs a second service and two places for billing state to disagree. Rejected for now; A keeps Stripe in one module, so moving to B later is contained.
- **C. A plus a provider trait** for Paddle or app stores later. Abstraction before it's needed. Rejected.

A private billing repo was discussed and dropped *(owner)*: legally fine (the owner holds the copyright through the CLA), but it hides only thin Stripe glue, and keeping server logic private would break "the hosted service runs the open code".

**Finding that shapes all three:** with Stripe's hosted Checkout and customer portal, no Stripe script runs on a Prio origin; the web app navigates to `checkout.stripe.com` / `billing.stripe.com` and back. The "billing origin" in the accounts spec reduces to server endpoints that answer with a Stripe URL.

## Decided: what gets built

Three plans, in order. Plan 1 doesn't depend on billing and is useful to self-hosters on its own.

### Plan 1: readiness (T1)

**Server protections before open signup** (plan 1's deferred list, `handoff-next.md` → "Left from plan 1 for later"):
- **Bounded memory.** A semaphore around Argon2 hashing (login, signup, password change and check, rotation commit/abort, anything that hashes) and one around sync write bodies, so concurrent requests can't reach 512 × 19 MiB. Sizes are settings with defaults derived from the Argon2 cost; a request that can't get a permit within a short wait answers `503` with `Retry-After`.
- **IPv6 rate-limit keys per /64** (IPv4 stays per address), in `ratelimit.rs`.
- **The sweeper removes dead rows:** expired or used tokens/sessions past their expiry, used or expired invites, email links and pairing grants, and push registrations of sessions that no longer exist.
- **No email address in a failed SMTP send's log line.**
- **Purge:** a failed purge at account delete or rotation commit is retried by the sweeper (as `sweep_unconfirmed` already does for its case) instead of leaving data for `admin orphans`; the global `sync_writes` lock is held per client id rather than for every account during a purge. (Designer's call on mechanism; the requirement is that one account's purge doesn't pause every account's writes.)
- **Rows left from 0.5's reviews:** drop the vestigial `sessions_decoy` index (schema version 4, with the `uid` column below; billing's columns then make version 5), the long doc line in `rotation.rs`, the undocumented `KEY_FORMAT` re-export in `api.rs`.

**The cross-account upload safeguard** (deferred by the owner on 2026-12-13, now needed: many users sharing a device or a browser). Tasks carry no account id; each client remembers which account its local data last synced with. `lastClientId` alone isn't enough (a key replacement changes the client id within one account), so `me` gains `"uid"`, a random UUID stable for the account's life (a schema step in plan 1: a `uid` column filled for existing accounts), and each client stores it next to `lastClientId`. A device upgraded from 0.5 with no stored uid treats an account whose `client_id` equals its `lastClientId` as the same account and stores the uid. On a sign-in to a **different** account while local data exists, it asks before anything is uploaded:
- **Add these tasks to <new account>**, or
- **Remove them from this device** (then the new account's tasks sync down), or Cancel.
On all three clients (CLI: a prompt, refused without a TTY unless a flag picks one). **Local-only devices are unaffected** *(owner: local-first must keep working)*: a device that never synced with any account (mode `local`, no stored uid) signing in keeps today's behaviour, adding its tasks to the account, with no new prompt. Billing never applies to local mode. This replaces keying local storage per account, which was considered and rejected in the deferred note.

**License notices:**
- Android: Flutter's built-in license registry and `showLicensePage` (no new package) in Settings → About, with the Rust bridge's crates added to the registry from a generated file.
- Web: a generated `licenses.txt` served with the bundle and linked from Settings, covering the npm packages and the wasm's crates.
- A **Source code** link in Settings → About on all clients (AGPL: hosted users must be offered the source).
- Images: the README and the images' labels link to the base images' upstream sources (GPL parts: glibc, busybox).
- The generators are build-time tools; see "Owner decisions" (they are new dependencies).

**CI:** raise or split the `android-emulator (integration)` group's timeout (it timed out on #28). Folded in here because it bites every PR.

### Plan 2: billing on the server

**Settings** (all optional; billing is on only when `BILLING=stripe` and the required ones are set; the server refuses to start with a partial set):
- `BILLING` (`off` default, `stripe`), `STRIPE_KEY` (a restricted key; never logged, redacted in `Debug` like `smtp_url`), `STRIPE_WEBHOOK_SECRET`, `STRIPE_PRICE_MONTH`, `STRIPE_PRICE_YEAR`, `STRIPE_TRIAL_DAYS` (passed to Checkout; Stripe runs the trial).
- `LAPSE_READ_ONLY_DAYS` (30), `LAPSE_NO_SYNC_DAYS` (30), `LAPSE_DELETE_DAYS` (30) *(owner: 30 each)*; deletion is at the sum (90).
- Billing requires SMTP and email confirmation (the server refuses to start without them when `BILLING=stripe`).
- `DONATE_URL` (optional, any billing mode; used only when billing is off).

The restricted key needs: Checkout Sessions write, Customer portal sessions write, Customers read/write, Subscriptions read. Nothing else (no refunds, charges or payouts). Exact permission names are Stripe's; the builder checks them in Stripe's docs.

**Schema version 5** (`accounts`): `stripe_customer` (text, null), `stripe_subscription` (text, null), `stripe_status` (text, null: Stripe's subscription status from the last re-fetch, so `trial` and `active` can be told apart), `trial_used` (integer, 0/1), `paid_until_ms` (integer, null), `billing_notice` (the last stage emailed), `data_deleted_ms` (integer, null). (`uid` arrives in plan 1's schema step.) Comped and trial accounts are just Stripe subscriptions, so there is no comp column.

**Account API** (`<prefix>/account/api/`, device session or a token with the account scopes):
- `info` gains `"billing": "off" | "stripe"` and, when off, `"donate_url"` if set.
- `me` gains, when billing is on, `"billing": {"status": "none" | "trial" | "active" | "read_only" | "no_sync" | "deleted", "paid_until": <ms|null>, "next_stage_at": <ms|null>, "data_deleted": <ms|null>}` and `"uid"` (plan 1). `none` = never subscribed.
- `POST billing/checkout {"interval": "month" | "year"}` → `{"url": "<Stripe Checkout URL>"}`. Refused with `403 email_unconfirmed` until the email is confirmed (no-card trials need the confirmed address as their only friction). Creates the Stripe customer on first use (email, account id in metadata) and a Checkout Session in subscription mode with Managed Payments on (`managed_payments[enabled]=true` per Stripe's Managed Payments Checkout guide; the prices' products need a tax code eligible for Managed Payments) and, **only if the account has never had a trial** (`trial_used = 0`; set when a trialing subscription is first seen), the trial, no required card (`payment_method_collection: if_required`, trial ending with no payment method → the subscription cancels), `client_reference_id` = account id, success and cancel URLs at `WEB_URL/#/billing/done` and `WEB_URL/#/billing/cancelled`. Refused with `409 already_subscribed` while a live subscription exists (the portal handles changes).
- `POST billing/portal` → `{"url": "<Stripe customer portal URL>"}`, for an account with a Stripe customer.
- Checkout and portal take a device session only, like password change (an agent token can't start or change a subscription). See "Left to the builder".

**Webhook:** `POST <prefix>/billing/webhook`, outside the account API's auth.
- Verifies `Stripe-Signature` (HMAC-SHA256 over `timestamp.body` with `STRIPE_WEBHOOK_SECRET`, constant-time compare, 5-minute tolerance) before parsing.
- Handles `checkout.session.completed`, `customer.subscription.created|updated|deleted`, `invoice.paid`. For each, it **re-fetches the subscription from Stripe** and sets the account's state from that answer: `trialing`/`active` → `paid_until` = the current period's end (the trial's end while trialing); `past_due`/`unpaid`/`canceled`/`incomplete_expired` → `paid_until` unchanged (the lapse counts from it; Stripe's retries happen inside read-only). The account is found by the Stripe customer id, or by `client_reference_id` on the first Checkout.
- Idempotent: processing an event twice gives the same state (state comes from the re-fetch, not the event). Unknown events answer `200` and are ignored. A failed Stripe call answers `500` so Stripe retries.

**Renewal grace:** enforcement and the read-only email start `RENEWAL_GRACE_HOURS` (default 72) after `paid_until`, so a renewal charged or webhooked a little late never shows a paying user as lapsed. The lapse stages count from `paid_until` + grace.

**Enforcement** (only with billing on; `paid_until` null = status `none`):
- `none`: sync refused at the gate with `402 subscription_required`. The account API stays open (sign in, devices, checkout).
- `trial`/`active`: unchanged.
- `read_only` (paid_until < now < +read-only days): reads pass; `add-version` and `add-snapshot` refused in the write path with `402 subscription_lapsed`.
- `no_sync` and `deleted`: all sync refused at the gate with `402 subscription_lapsed`.
- Always open, in every stage: the account API, checkout and portal, sign-in, export (export is on-device).
- Enforcement is computed from `paid_until` and now on each request; no stage flag gates it (so a renewal takes effect at the next request).

**The sweeper** (hourly) per billed account: emails each stage once (`billing_notice` records the last), a week before no-sync and a week before deletion; at deletion time it purges the account's sync data under the write lock (plan 1's per-client lock), **keeping the client id**, stamps `data_deleted_ms`, and emails. A failed purge is retried next sweep.

**Coming back after a deletion is silent** *(owner: "can't the server just see they've paid now?")*. Devices stay signed in throughout (the gate reads the account on every sync anyway, so the paid-until check costs nothing extra; no per-period token). After renewal, a device's next sync finds the server's history gone and the core reports `HistoryMismatch` (`crates/prio-core/src/sync.rs` `classify`: `410` on `get-child-version`, or `OutOfSync`). When `me.billing.data_deleted` is later than the device's last successful sync, the client resolves it on its own, with no prompt: if the server holds no data, it **uploads** the device's tasks (the core's upload op); if another device already uploaded, it **rejoins** with the conflict-checked replay (`JoinMode::Rejoin`), so its edits since the lapse are kept. Exactly what an emptied history answers for a device's base version (`410`, `404`, or a nil-version answer) is inferred, not checked: plan 2's first task pins it with a test, and the client logic follows the observed answer. A message says once that the server's copy was restored from this device.

**Renewal after deletion:** the webhook sets `paid_until`; `data_deleted_ms` stays as history; the first device to sync uploads.

**Operator:** `admin list` gains a BILLING column (status and paid-until). No admin command changes billing state; Stripe's dashboard is the place. `docs/self-hosting.md` gets "Billing (hosted operators)": Stripe setup (restricted key and its permissions, webhook endpoint and events, prices, trial, Managed Payments, the customer portal's settings), the lapse settings, and **rotating the Stripe key and webhook secret**.

**First task, a gate (like 0.5's "prove it"):**
- **Read-only works with TaskChampion.** Against a local server that refuses `add-version`/`add-snapshot` with `402`, a device with local edits still applies the versions it pulled, keeps its edits, and uploads them once writes are allowed again (`Fault::Refuse` in `crates/prio-core/src/engine.rs` tests is the starting point). If pulled versions are rolled back with the refused push, stop and bring it to the owner before building enforcement.
- **Stripe test mode supports the flow under Managed Payments:** a no-card trial (`payment_method_collection: if_required`, cancel on trial end without a payment method), the customer portal, and a restricted key with the listed permissions. If no-card trials aren't allowed under Managed Payments, the trial requires a card (the owner's fallback, "Owner decisions" 2): drop `if_required` and say so in the PR. The agent opens Stripe in Chrome and the owner does the account steps.
- **What an emptied history answers.** After a purge that keeps the client id, a test pins what a device's sync with an old base version gets, and what the core reports, so plan 3's silent upload or rejoin keys on the real answer.

**Tests:** a fake Stripe (an axum server in the tests, the API base URL a test-only setting) for checkout, portal, re-fetch and failures; webhook signature tests (good, bad, stale, replayed); enforcement per stage on each route; the sweeper's emails and deletion with a clock; the upgrade from schema 4. CI never talks to Stripe.

### Plan 3: billing in the clients

- **Core:** `crates/prio-core/src/sync.rs` `classify` maps `402` to `Kind::Other` today; add a kind (and `PrioError` variant) for each code, so the CLI, wasm and bridge get typed statuses rather than new text on an error.
- **Statuses:** `subscription_required` and `subscription_lapsed` (with `me`'s stage) on web, Android and the CLI, foreground and background. Read-only shows "Your subscription has lapsed. Changes stay on this device until you renew." and keeps receiving changes; no-sync and deleted say so with the date from `next_stage_at`. Never treated as signed out or as an error that clears anything.
- **Settings → Account:** a Subscription row: "Free trial until …", "Renews …", "Lapsed …", with **Start free trial** (status `none`; picks month or year), and **Manage subscription** (portal). The buttons call checkout or portal and open the URL: the web navigates (same tab; it returns to `#/billing/done`); Android opens the browser; the CLI prints the URL (`prio account` shows the status line; `prio subscribe [--year]` and `prio billing` print the links; names are the builder's call).
- **After signup** with billing on: once the email is confirmed, the sign-in flow's last step offers **Start your free trial** (skippable; the device works locally meanwhile).
- **`#/billing/done`** re-reads `me` and shows the new status.
- **Donate:** with billing off and `donate_url` set, Settings → About shows **Support Prio** (web link; Android browser; the CLI's `prio --version` or `prio account` prints it, builder's call). README gets the link too.
- **Manual pass** in Stripe **test mode** (see "Owner decisions"): trial without card, checkout month and year, portal cancel, a lapse driven by the test clock, renewal after deletion.

## Owner decisions (answered 2026-12-13)

1. **Coming back after the day-90 deletion:** silent; same client id, the client uploads or rejoins on its own (above).
2. **If Managed Payments doesn't allow no-card trials:** require a card for the trial.
3. **The cross-account prompt:** approved as written, with the account `uid` and the local-only rule.
4. **License-notice generators:** `cargo-about` and a Vite/Rollup license plugin are approved. The license audit (2026-12-11) found nothing blocking a paid hosting service.
5. **`mobile_scanner`:** kept for now and listed in the notices. An F-Droid release (with a ZXing-based scanner such as `flutter_zxing`, and F-Droid's own packaging) is parked as its own item.
6. **Opening links on Android:** `url_launcher` (approved).
7. **Stripe test mode:** when plan 2 or 3 reaches it, the agent opens Stripe in Chrome and the owner does the account steps (account, Managed Payments, a test-mode restricted key and webhook secret into a git-ignored env file, the Stripe CLI login). The agent never handles live keys.
8. **Trial length:** 7 days, the default in the docs (`STRIPE_TRIAL_DAYS=7`).

## Left to the builder (designer's calls, flagged for the owner)

- Sync refusals use `402` with codes `subscription_required` / `subscription_lapsed`; clients key on the code.
- Checkout and portal need the account scopes a password change needs (no token scope for billing).
- Read-only refuses `add-snapshot` as well as `add-version` (the server asks for snapshots; a device keeps working without one).
- The per-client purge lock mechanism, the semaphore sizes and the `503` wait.
- One trial per account (`trial_used`); Stripe doesn't enforce it on its own.
- Billing is meant to be switched on for a new hosted server. Accounts that exist when it's switched on (or are made with `admin create-user`) start as `none` and go through checkout like anyone; there is no grandfathering. A `none` account holds no server data (its sync is refused), so nothing piles up.
- CLI command names for billing and donate.
- Email wording (short, no task content, one link to `WEB_URL`).

## Open questions (for later, not blocking)

- Monthly at $1 loses about a third of each charge to fees; the owner keeps it (yearly is promoted).
- Selling worldwide relies on Managed Payments' country coverage and its availability to US sellers; confirm on Stripe's page during plan 2.
- **Parked:** an F-Droid release (a ZXing-based scanner such as `flutter_zxing` in place of `mobile_scanner`, F-Droid's build-from-source packaging; F-Droid has no billing, and may flag a link to Stripe as a non-free network service, unchecked).
- If the app ever goes to Google Play: whether the Manage subscription and Support Prio links may stay.
