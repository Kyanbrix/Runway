# Accounts with Supabase: required sign-in, shared AI key

Date: 2026-12-19

## Intent

Runway has one user: the owner. They want to sign in (Google, Facebook, Discord,
or email and password) on each of their devices, have their data follow their
account automatically, and have AI review just work on their OpenAI key held
server-side, without pasting a key or setting up a Neon connection string and
passphrase on every device.

## Goals

- Sign-in is required to use the app (desktop and Android). The first screen of
  a fresh install is the sign-in screen.
- Sign in with Google, Facebook, Discord, or email and password (sign up, sign
  in, reset password).
- Each account's data syncs across that person's devices automatically, using
  the existing three-way merge (`finance_core::sync::merge`).
- AI review uses one OpenAI key held server-side by the owner. No key reaches
  any device.
- Remove from the app: the OpenAI key input (Settings "AI review" section,
  `set_ai_key`), the "add OPENAI_API_KEY to openai.env" hint on Suggestions,
  and the whole Neon sync setup (connection string, passphrase, repeat
  passphrase, "Turn on/off sync").

## Non-goals

- No other users: no invites, no admin panel, no shared/joint budgets, no
  in-app account deletion, no Facebook "Live" mode or public privacy policy
  (the owner is the Meta app's admin, so development mode is enough).
- No AI usage limits (per-account or global).
- No payment or subscription billing for users.
- No iOS / macOS work.
- No migration of data from a user's old Neon sync row. A device's local data is
  carried into the account on first sign-in (see "First sign-in"); that covers it.

## Anti-goals (would be a failure even if it works)

- The OpenAI key, or the Supabase service-role key, ends up inside the
  installer, the APK, or the web view.
- One account can read or overwrite another account's data.
- Someone other than the owner can spend the OpenAI key (the publishable
  key ships in the app and sign-up is open, so the function must check who
  is calling).
- The app stops working offline after the person has signed in once.
- A device's existing data is silently thrown away on first sign-in.

## Constraints

- Existing architecture (see CLAUDE.md): logic in `finance-core` with tests
  there; UI (`ui`, Dioxus web/WASM) and Tauri (`src-tauri`) stay thin. Secrets
  stay out of the web view; network calls live in `src-tauri`.
- Persisted JSON: new `AppData` fields need `#[serde(default)]`.
- Android build must stay free of aws-lc (rustls + ring, as now).
- CSP stays as is (`'unsafe-eval'` kept); the web view makes no new network
  connections because all Supabase traffic goes through Tauri commands.
- `dx serve` browser preview has no Tauri, so it cannot sign in.

## Approaches considered

1. **Supabase via Tauri commands in Rust (chosen).** `src-tauri` calls Supabase
   Auth (GoTrue) and the REST API (PostgREST) and invokes an Edge Function with
   `reqwest`. Session tokens are stored in the app-data folder (mode 600), like
   `sync-link.json` today. Fits the "keys never reach the web view" rule and
   reuses the existing HTTP client and merge flow.
2. **supabase-js inside the web view.** Would need a JS bundle beside the
   Dioxus WASM app, a looser CSP (`connect-src` to Supabase), and tokens in
   `localStorage`. Rejected.
3. **Own server (e.g. axum on a host) instead of Supabase.** More to run and
   secure; the user chose Supabase.

OAuth return path:

- **Desktop (chosen): loopback.** The app starts a one-shot HTTP listener on
  `127.0.0.1` on a free port, opens the system browser to Supabase's authorize
  URL with `redirect_to=http://127.0.0.1:<port>/auth/callback`, receives the
  `code`, shows a "You can close this tab" page, and exchanges the code.
- **Android (chosen): custom-scheme deep link** `app.runway.budget://auth/callback`
  via an intent filter on `MainActivity` (singleTask already). Deep links on
  desktop were rejected: Linux registration depends on the package format and
  doesn't work in `npm run dev`.

Data storage:

- **One row per account, plain JSON, protected by Row Level Security (chosen).**
  The passphrase is gone, so there is nothing per-user to derive an
  encryption key from; the owner can technically read stored data. The user
  accepted this when asking to drop the passphrase.

## Design

### Supabase project (owner sets up once)

- Auth providers: Email (with email confirmation), Google, Facebook, Discord.
- Project: `https://msysbulwsyzyhgdotwsu.supabase.co`, publishable key
  `sb_publishable_iQmkM69dtY2QLN84l9LZQw_hBTBJyuC` (public by design). As of
  2026-12-19 Email (with confirmation), Google, Facebook and Discord are all
  enabled by the owner. The Supabase CLI is installed (npm, `npx supabase`,
  v3.7.0) but not yet logged in.
- Identity linking: Supabase links identities that share a verified email, so
  Google, Facebook, Discord and email sign-ins with the same address share one account
  and one copy of the data. A different address is a separate account with
  separate data.
- Redirect URL allow-list: `http://127.0.0.1:*/auth/callback` (desktop
  loopback, any port) and `app.runway.budget://auth/callback` (Android).
- Flow: PKCE (`/auth/v1/authorize?provider=...&code_challenge=...&code_challenge_method=s256`,
  then `POST /auth/v1/token?grant_type=pkce`).
- Table `public.user_data`:
  `user_id uuid primary key references auth.users on delete cascade,
  rev bigint not null default 0, data jsonb, updated_at timestamptz not null default now()`.
  RLS on; select/insert/update policies `user_id = auth.uid()`. No delete policy.
- Edge Function `ai-review` (Deno/TypeScript), secrets `OPENAI_API_KEY`,
  `ALLOWED_EMAILS` (comma-separated; the owner's addresses), optional
  `OPENAI_MODEL` (default `ai::DEFAULT_MODEL`, `gpt-6.2-sol`):
  - deployed with `--no-verify-jwt` and verifies the caller itself with
    `supabase.auth.getUser(token)` (works with the project's new
    `sb_publishable_` keys and asymmetric JWT signing);
  - (Designer's call) refuses with "This account isn't allowed to use AI
    review." unless the user's email is in `ALLOWED_EMAILS`. This is the only
    thing standing between the open sign-up and the owner's key;
  - takes the request body the app builds (`ai::request_body`), overwrites
    `model`, forces `store: false`, and forwards it to
    `https://api.openai.com/v1/responses`. No usage limits;
  - returns OpenAI's raw reply so `ai::parse_response` works unchanged.
- Everything above is committed as `supabase/migrations/*.sql` and
  `supabase/functions/ai-review/index.ts`, plus a short setup section in
  README (redirect URLs, secrets, provider notes). The owner runs
  `npx supabase login`; the builder then links the project, pushes the
  migration, deploys the function, and the owner sets the `OPENAI_API_KEY`
  secret themselves (`npx supabase secrets set`) so the key never passes
  through the builder.

### App configuration

- The Supabase project URL and publishable key are public by design and
  are compiled into `src-tauri` (`env!`/`option_env!` from build-time env, read
  from the repo `.env` during development; `.env.example` lists
  `SUPABASE_URL` and `SUPABASE_PUBLISHABLE_KEY`). `OPENAI_API_KEY` leaves `.env` and
  `.env.example`; it now lives only as a Supabase secret.

### Session (src-tauri, new module `auth.rs`)

- Stores `{access_token, refresh_token, expires_at, user: {id, email, name, provider}}`
  in `session.json` in the app-data folder via `write_private`.
- Before any Supabase call, refreshes the access token if it expires within
  60 s (`POST /auth/v1/token?grant_type=refresh_token`). A refused refresh
  (revoked/expired) clears the session and reports "signed out" to the UI.
- Commands:
  - `auth_status` → `{ signed_in: bool, user: Option<{email, name, provider}> }`
    (no network call; works offline).
  - `auth_oauth(provider: "google" | "facebook" | "discord")` → desktop: loopback flow,
    resolves when the browser returns or after 5 minutes (cancel = error
    "Sign-in was cancelled."). Android: opens the browser and resolves when
    the deep link arrives.
  - `auth_sign_up(email, password, name)` → Supabase emails a 6-digit
    confirmation code (confirm-signup template uses `{{ .Token }}`, so no
    hosted page or Site URL is needed); `auth_verify_signup(email, code)`
    verifies it (`/auth/v1/verify`, type `signup`) and signs the user in.
    (Designer's call: same code pattern as password reset.)
  - `auth_sign_in(email, password)`.
  - `auth_reset_request(email)` → Supabase emails a 6-digit code (recovery
    email template uses `{{ .Token }}`), and `auth_reset_confirm(email, code, new_password)`
    verifies it (`/auth/v1/verify`, type `recovery`) and sets the password.
  - `auth_sign_out` → best-effort `POST /auth/v1/logout`, then deletes
    `session.json`, `sync-base.json` and the local data file (and its backup).
- PKCE verifier from `getrandom` + SHA-256 (add `sha2`, `base64`).

### Sync (replaces `cloud.rs` and the Neon commands)

- `sync_read` → `GET /rest/v1/user_data?select=rev,data` with the user's token.
  No row → `{data: None, rev: None}`.
- `sync_commit(json, write_shared, rev)` keeps its meaning:
  - `rev = None` → `POST` insert with `Prefer: return=minimal`;
    a conflict (another device inserted first) returns `false`.
  - `rev = Some(n)` → `PATCH /rest/v1/user_data?rev=eq.n` setting
    `rev = n + 1`, `data`, `updated_at`, with `Prefer: return=representation`;
    zero rows updated returns `false`.
  - On success writes `sync-base.json` as now.
- `Store::sync_now`, `sync_round`, the 10-minute / back-in-view schedule and
  the merge are unchanged. "Sync on" now means "signed in"; the throttle can
  stay (cheap on Supabase too).
- Removed: `cloud.rs`, `sync_check`, `sync_enable`, `sync_disable`,
  `sync_status`'s `host`, `sync-link.json`, the `tokio-postgres*`, `rustls`,
  `webpki-roots`, `tokio` deps if nothing else needs them, and the Settings
  `SyncSection`. `finance_core::vault` stays in the crate but is unused by
  the app (deletion is the builder's call; its tests must keep passing if kept).
- Existing `sync-link.json` / `sync-base.json` files from Neon sync are deleted
  on first run of this version.

### First sign-in on a device

(Designer's call) The device records which account its local data belongs to
(`owner_id` in `session.json`'s sibling `data-owner.json`, kept when a session
ends involuntarily). On sign-in:

- Same account as `data-owner.json` → resume silently: keep local data and
  `sync-base.json`, run a normal sync round.
- Different account → the previous account's local data and `sync-base.json`
  are deleted before anything else (they were synced to that account, or are
  lost if not), so one account's data can never be combined into another's.
- No owner recorded (data from before this version, or a fresh install) →
  the rules below.

After a successful sign-in, the app reads the account's row:

- Account has no data → this device's data (if any) becomes the account's data
  (normal sync round with no base).
- Account has data, device has none (no transactions, cards, debit accounts) →
  use the account's data.
- Both have data → the existing choice, reworded: "This account already has
  Runway data from another device, and this device has data too." Buttons:
  "Combine both" / "Use only my account's data". (No cancel: sign-in is required.)

### UI

- New page-less screen `SignIn` (`ui/src/pages/sign_in.rs`), shown by `App`
  before onboarding whenever `auth_status.signed_in` is false:
  ```
              Runway
     Your budget, on every device.

   [ G  Continue with Google    ]
   [ f  Continue with Facebook  ]
   [ d  Continue with Discord   ]
   ─────────── or ───────────
   Email     [               ]
   Password  [               ]
   [ Sign in ]
   Create an account · Forgot password?
  ```
  Create-account and reset-password are modes of the same screen (name, email,
  password, repeat password / email → code → new password). While an OAuth
  sign-in waits: "Finish signing in in your browser…" with a Cancel button.
  Errors from Supabase are shown in plain words ("Wrong email or password.",
  "That email already has an account.", "Confirm your email first.").
- `App` order: Loading → (not signed in → SignIn) → (first-sign-in choice if
  needed) → (not onboarded → Onboarding) → main app.
- Settings: replace `SyncSection` and `AiKeySection` with an "Account" section:
  signed-in name/email and provider, sync state ("Synced" / last error with
  "Sync now"), and "Sign out" (confirm dialog: "Sign out? Runway removes your
  data from this device. It stays in your account."). Sign-out first runs a
  final sync; if that fails it warns that unsynced changes will be lost and
  asks again.
- Suggestions: AI button shows whenever signed in (no `configured` check).
  Hint text: "Sends your monthly totals, card, debit, goal and subscription
  figures to OpenAI. Transaction notes stay on your device." Errors from the
  function (e.g. not on the allow-list) are shown as is.
- `ai_status` command goes away; the model name, if shown, isn't needed.
- Android Back on the sign-in screen leaves the app (no dialog to close, no
  Overview nav item present) — verify `MainActivity.kt` behaves.

### Browser preview (`dx serve`)

No Tauri, so no sign-in: the preview skips the sign-in screen and runs on
`localStorage` as today, with AI hidden. This is a development aid only.

### Offline

`auth_status` reads `session.json` without the network, so a signed-in person
opens the app offline. Sync errors show as today. Token refresh failing
because of no network is not a sign-out; only an explicit refusal from
Supabase is.

## Testing

- `finance-core`: unchanged logic keeps its tests. Any new pure helpers (PKCE
  challenge, first-sign-in decision "use local / use account / ask", error
  message mapping) go in `finance-core` with unit tests.
- `src-tauri`: request building and response handling for sync and auth are
  tested against a mocked HTTP layer or, gated like the existing DB test, a
  real Supabase project via `RUNWAY_TEST_SUPABASE_URL` / `RUNWAY_TEST_SUPABASE_PUBLISHABLE_KEY`
  plus a test user.
- RLS: a SQL test (or gated integration test) that user B cannot read or
  update user A's row.
- Edge Function: a Deno test for the allow-list check and the model override
  (or a manual curl check if Deno isn't installed).
- Manual: Google, Facebook, Discord and email sign-in on Linux desktop and the Android
  emulator; two devices on one account merging; sign-out wiping local data.

## Left to the builder

- Exact Rust module layout inside `src-tauri`, and whether to keep
  `finance_core::vault`.
- Loopback listener implementation (a minimal `std::net`/tokio listener is
  enough; a plugin is fine if it builds for Android or is desktop-only).
- How Android delivers the deep link to the waiting `auth_oauth` call
  (`tauri-plugin-deep-link` or a small `MainActivity.kt` hook).
- Copy polish beyond the strings above, and styling within `main.css`.
