# Accounts with Supabase Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Required sign-in (Google, Facebook, Discord, email) backed by Supabase; per-account data sync replacing Neon + passphrase; AI review through a Supabase Edge Function holding the OpenAI key.

**Architecture:** Pure helpers (PKCE, URLs, callback parsing, error wording, first-sign-in decision, session types) live in `finance-core::auth` with tests. `src-tauri` gets a `supabase.rs` HTTP client (reqwest) and an `auth.rs` session store; all Supabase traffic goes through Tauri commands so tokens never reach the web view. The UI adds a sign-in screen in front of onboarding and swaps the Settings sync/AI-key sections for an Account section. The existing three-way merge and `Store::sync_now` loop are kept; only the transport changes.

**Tech Stack:** Rust 2024, Tauri 2.13, Dioxus 0.7.10 web, reqwest 0.12 (rustls), Supabase Auth (GoTrue, PKCE) / PostgREST / Edge Functions (Deno), Supabase CLI 3.7 via `npx supabase`.

**Spec:** `docs/superpowers/specs/2026-12-19-accounts-supabase-design.md`

## Global Constraints

- Supabase URL `https://msysbulwsyzyhgdotwsu.supabase.co`, publishable key `sb_publishable_iQmkM69dtY2QLN84l9LZQw_hBTBJyuC` (public; compiled in as constants, overridable by `option_env!("SUPABASE_URL")` / `option_env!("SUPABASE_PUBLISHABLE_KEY")`).
- Every Supabase request sends header `apikey: <publishable key>`; user calls also send `Authorization: Bearer <access_token>`.
- Desktop OAuth redirect: `http://127.0.0.1:<port>/auth/callback`. Android: `app.runway.budget://auth/callback`.
- The OpenAI key never appears in the repo, the app, or a command line the builder runs. `OPENAI_API_KEY` is already a Supabase secret (set by the owner). `ALLOWED_EMAILS` is set by the owner (the builder never types the owner's email into an external service).
- New persisted fields `#[serde(default)]`. Money stays `i64` cents. No aws-lc (rustls + ring only). CSP unchanged.
- `cargo test -p finance-core`, `cargo clippy -p finance-core --all-targets`, `cargo check -p runway`, `cargo clippy -p runway-ui --target wasm32-unknown-unknown` stay clean after every task.
- No AI usage limits of any kind.
- Commits only when the owner asks; each task ends at a reviewable state instead.
- `dx serve` browser preview (no Tauri) skips sign-in and keeps `localStorage`; AI and sync hidden there.

## Review Focus

1. **No network at launch with a saved session** → app opens straight to the data, sync shows an error, no sign-out. (Task 4: `refresh_failure_kind` test; Task 6 manual check.)
2. **Supabase refuses the refresh token** (revoked, signed out elsewhere) → session file removed, sign-in screen shown, local data and `data-owner.json` kept. (Task 1 `refresh_failure_kind`; Task 4.)
3. **Two devices write the first row at the same time** → loser gets `false` (HTTP 409 on insert), reruns and merges; nothing lost. (Task 1 `insert_conflict_is_lost_race`; Task 4.)
4. **Browser tab closed / never returns during desktop OAuth** → after 5 minutes, or on Cancel, the command errors "Sign-in was cancelled." and the listener port is released. (Task 4 cancel path; Task 6 manual.)
5. **Callback arrives with `error=access_denied`** (user pressed Cancel at Google/Facebook/Discord) → plain message, no exchange attempted. (Task 1 `parse_callback` test.)

---

### Task 1: `finance-core::auth` pure helpers

**Files:**
- Create: `crates/finance-core/src/auth.rs` (module + `#[cfg(test)] mod tests`)
- Modify: `crates/finance-core/src/lib.rs` (`pub mod auth;`), `crates/finance-core/Cargo.toml` (add `sha2 = { version = "0.10", default-features = false }`, `base64 = { version = "0.22", default-features = false, features = ["alloc"] }`), `crates/finance-core/src/model.rs` (add `AppData::has_user_data`), `crates/finance-core/src/persist.rs` (add `remove_all`)

**Interfaces — Produces:**
- `pub const SESSION_ENDED: &str = "Your sign-in has ended. Sign in again.";` (exact error string every command returns when the session is gone; UI compares by equality)
- `pub const CANCELLED: &str = "Sign-in was cancelled.";`
- `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct User { pub id: String, pub email: Option<String>, pub name: Option<String>, pub provider: String }`
- `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Session { pub access_token: String, pub refresh_token: String, pub expires_at: i64 /* unix seconds */, pub user: User }`
- `pub fn session_from_token_response(body: &str, now_unix: i64) -> Result<Session, String>` — reads GoTrue's `{access_token, refresh_token, expires_in, expires_at?, user:{id,email,user_metadata:{full_name|name},app_metadata:{provider}}}`.
- `pub fn needs_refresh(session: &Session, now_unix: i64) -> bool` — true when `expires_at - now_unix < 60`.
- `pub fn pkce_challenge(verifier: &str) -> String` — base64url (no padding) of SHA-256.
- `pub fn pkce_verifier(random: &[u8; 32]) -> String` — base64url (no padding) of the bytes (43 chars).
- `pub fn authorize_url(base: &str, provider: &str, redirect_to: &str, challenge: &str) -> String` → `{base}/auth/v1/authorize?provider={provider}&redirect_to={urlencoded}&code_challenge={challenge}&code_challenge_method=s256`
- `pub fn parse_callback(target: &str) -> Result<String, String>` — accepts a request target (`/auth/callback?code=...`) or full URL; returns the `code`; on `error`/`error_description` returns `CANCELLED` when `error=access_denied`, else `"Sign-in failed: {error_description}"`.
- `pub fn auth_error_message(status: u16, body: &str) -> String` — maps GoTrue errors (`error_code` / `msg` / `error_description`) to copy: `invalid_credentials` → "Wrong email or password."; `user_already_exists`/`email_exists` → "That email already has an account."; `email_not_confirmed` → "Confirm your email first. Check your inbox for the code."; `otp_expired` → "That code has expired or is wrong. Ask for a new one."; `weak_password` → "Use a longer password (at least 8 characters)."; status 429 → "Too many tries. Wait a minute and try again."; else "Sign-in failed: {msg}".
- `#[derive(Debug, PartialEq)] pub enum RefreshFailure { SessionEnded, Offline }` and `pub fn refresh_failure_kind(status: Option<u16>) -> RefreshFailure` — `None` (no HTTP response) or 5xx → `Offline`; 400/401/403 → `SessionEnded`.
- `#[derive(Debug, PartialEq, Clone, Copy)] pub enum FirstSync { UseLocal, UseAccount, Ask }` and `pub fn first_sync(local_has_data: bool, account_has_data: bool) -> FirstSync` — (any, false) → UseLocal; (false, true) → UseAccount; (true, true) → Ask.
- `pub fn sync_insert_lost_race(status: u16) -> bool` — 409 → true.
- `AppData::has_user_data(&self) -> bool` — any transactions, cards, or debit accounts (moves the inline check from `ui/src/pages/settings.rs:220`).
- `persist::remove_all(dir: &Path) -> Result<(), String>` — removes `DATA_FILE` and `BACKUP_FILE`, ignoring NotFound.

- [ ] **Step 1: Write failing tests** in `auth.rs`:
  - `pkce_matches_rfc7636_example`: `pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk") == "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"`; `pkce_verifier(&[0u8;32]).len() == 43`.
  - `authorize_url_encodes_redirect`: for `("https://x.supabase.co","discord","http://127.0.0.1:5555/auth/callback","abc")` equals `https://x.supabase.co/auth/v1/authorize?provider=discord&redirect_to=http%3A%2F%2F127.0.0.1%3A5555%2Fauth%2Fcallback&code_challenge=abc&code_challenge_method=s256`.
  - `parse_callback_reads_code_and_errors`: `/auth/callback?code=xyz&state=1` → `Ok("xyz")`; `app.runway.budget://auth/callback?code=q%2Bw` → `Ok("q+w")`; `/auth/callback?error=access_denied&error_description=User+denied` → `Err(CANCELLED)`; `/auth/callback?error=server_error&error_description=Bad+thing` → `Err("Sign-in failed: Bad thing")`; `/auth/callback` → `Err` starting with `"Sign-in failed"`.
  - `token_response_builds_session`: body with `expires_in: 3600`, no `expires_at`, `user_metadata.full_name: "K"`, `app_metadata.provider: "google"`, now=1000 → `expires_at == 4600`, `user.name == Some("K")`, `user.provider == "google"`.
  - `refresh_timing`: `needs_refresh` true at `expires_at - 59`, false at `expires_at - 61`.
  - `refresh_failure_kind`: `None`→Offline, `Some(503)`→Offline, `Some(400)`→SessionEnded, `Some(401)`→SessionEnded.
  - `error_wording`: `auth_error_message(400, r#"{"error_code":"invalid_credentials","msg":"Invalid login credentials"}"#) == "Wrong email or password."`; 429 → "Too many tries. Wait a minute and try again."; `{"error_code":"email_not_confirmed"}` → the confirm copy.
  - `first_sync_table`: the four combinations above.
  - `insert_conflict_is_lost_race`: 409 → true, 201 → false.
  - In `persist.rs` tests: `remove_all_deletes_data_and_backup` (save twice so a backup exists, `remove_all`, both paths gone; calling again is `Ok`).
  - In `model.rs` tests: `has_user_data` false for `AppData::default()`, true after `add_card`.
- [ ] **Step 2:** `cargo test -p finance-core auth` → fails to compile (module missing).
- [ ] **Step 3:** Implement the items above. Percent-decoding/encoding by hand (no new dep): encode everything except `A-Za-z0-9-._~`; decode `%XX` and `+`→space in query values.
- [ ] **Step 4:** `cargo test -p finance-core` → all pass; `cargo clippy -p finance-core --all-targets` clean; `cargo check -p runway-ui --target wasm32-unknown-unknown` still builds (sha2/base64 compile for wasm).

---

### Task 2: Supabase project: table, policies, email templates, redirect URLs, Edge Function

**Files:**
- Create: `supabase/config.toml` (via `npx supabase init`; keep only what init writes), `supabase/migrations/20261219000000_user_data.sql`, `supabase/functions/ai-review/index.ts`
- Modify: `.gitignore` (add `/supabase/.temp`, `/supabase/.branches`)

**Interfaces — Produces:**
- Table `public.user_data(user_id uuid primary key default auth.uid() references auth.users on delete cascade, rev bigint not null default 0, data jsonb, updated_at timestamptz not null default now())`; RLS enabled; policies for `select`, `insert` (with check), `update` (using + with check) all `user_id = (select auth.uid())`; `before update` trigger setting `updated_at = now()`. Grants: `select, insert, update` to `authenticated` only.
- `POST {URL}/functions/v1/ai-review` with user bearer token and the `ai::request_body` JSON; returns OpenAI's raw reply. Errors in OpenAI's shape `{"error":{"message":"..."}}` with status 401 (no/invalid token) or 403 (`"This account isn't allowed to use AI review."`).

- [ ] **Step 1:** `npx supabase init` (accept defaults, no VS Code/IntelliJ settings), add `.gitignore` lines. The project is already linked (`supabase/.temp/linked-project.json`); if not, `npx supabase link --project-ref msysbulwsyzyhgdotwsu`.
- [ ] **Step 2:** Write the migration (table, RLS, policies, trigger, grants, `revoke all on public.user_data from anon`).
- [ ] **Step 3:** `npx supabase db push` → applies one migration.
- [ ] **Step 4: Verify RLS from outside:** `curl -s "$URL/rest/v1/user_data?select=*" -H "apikey: $KEY"` → `[]` or a 401/permission error, never rows.
- [ ] **Step 5:** Write `ai-review/index.ts` (Deno, `Deno.serve`, `jsr:@supabase/supabase-js@2`):
  - `OPTIONS` → 204; non-`POST` → 405.
  - Read bearer token; `createClient(SUPABASE_URL, SUPABASE_ANON_KEY).auth.getUser(token)`; failure → 401 `"Sign in again to use AI review."`.
  - `ALLOWED_EMAILS` split on commas, trimmed, lowercased; user email lowercased must be in it (empty/unset list → 403 for everyone).
  - Parse body as JSON; set `model = Deno.env.get("OPENAI_MODEL") ?? "gpt-6.2-sol"`, `store = false`; POST to `https://api.openai.com/v1/responses` with `Authorization: Bearer ${OPENAI_API_KEY}`; return reply text and status unchanged, `content-type: application/json`.
- [ ] **Step 6:** `npx supabase functions deploy ai-review --no-verify-jwt` → deployed.
- [ ] **Step 7: Verify:** `curl -s -X POST "$URL/functions/v1/ai-review" -H "apikey: $KEY" -d '{}'` → 401 with `error.message`.
- [ ] **Step 8: Auth config via Management API** (token from the CLI login; read current config first with `GET https://api.supabase.com/v1/projects/msysbulwsyzyhgdotwsu/config/auth`, then `PATCH` only these keys):
  - `uri_allow_list`: existing entries plus `http://127.0.0.1:*/auth/callback,app.runway.budget://auth/callback`.
  - `mailer_templates_confirmation_content`: "Your Runway confirmation code is <strong>{{ .Token }}</strong>." (subject `mailer_subjects_confirmation`: "Your Runway code").
  - `mailer_templates_recovery_content`: "Your Runway password reset code is <strong>{{ .Token }}</strong>." (subject `mailer_subjects_recovery`: "Reset your Runway password").
  - Re-`GET` and confirm the values; confirm `external_google_enabled`, `external_facebook_enabled`, `external_discord_enabled` are still true.
- [ ] **Step 9: Hand-off to owner** (print in the summary, don't run): `npx supabase secrets set ALLOWED_EMAILS=<your emails, comma-separated>`.

---

### Task 3: `src-tauri` Supabase client and session store

**Files:**
- Create: `src-tauri/src/supabase.rs`, `src-tauri/src/auth.rs`
- Modify: `src-tauri/Cargo.toml` (add `tauri-plugin-opener = "2"`; `getrandom` stays; add tokio features `["net", "io-util", "time", "sync"]`)

**Interfaces — Consumes:** Task 1 (`Session`, `session_from_token_response`, `needs_refresh`, `refresh_failure_kind`, `auth_error_message`, `SESSION_ENDED`, `sync_insert_lost_race`).

**Interfaces — Produces (`supabase.rs`, all `async`, errors as user-facing `String`):**
- `pub const URL: &str`, `pub const KEY: &str` (Global Constraints values, `option_env!` override).
- `pub async fn sign_in_password(email: &str, password: &str) -> Result<Session, String>` → `POST /auth/v1/token?grant_type=password`.
- `pub async fn sign_up(email: &str, password: &str, name: &str) -> Result<(), String>` → `POST /auth/v1/signup` `{email,password,data:{full_name:name}}`.
- `pub async fn verify_otp(email: &str, code: &str, kind: &str /* "signup" | "recovery" */) -> Result<Session, String>` → `POST /auth/v1/verify` `{type,email,token}`.
- `pub async fn request_recovery(email: &str) -> Result<(), String>` → `POST /auth/v1/recover`.
- `pub async fn set_password(session: &Session, password: &str) -> Result<(), String>` → `PUT /auth/v1/user`.
- `pub async fn exchange_code(code: &str, verifier: &str) -> Result<Session, String>` → `POST /auth/v1/token?grant_type=pkce` `{auth_code, code_verifier}`.
- `pub async fn refresh(refresh_token: &str) -> Result<Session, (Option<u16>, String)>` → `POST /auth/v1/token?grant_type=refresh_token`.
- `pub async fn sign_out(session: &Session)` → `POST /auth/v1/logout`, errors ignored.
- `pub struct Remote { pub data: Option<String>, pub rev: Option<i64> }`
- `pub async fn read_data(session: &Session) -> Result<Remote, String>` → `GET /rest/v1/user_data?select=rev,data`; `data` re-serialized to a JSON string.
- `pub async fn write_data(session: &Session, json: &str, rev: Option<i64>) -> Result<bool, String>` → `None`: `POST /rest/v1/user_data` `{user_id, rev:1, data}` (`Prefer: return=minimal`), 409 → `false`; `Some(n)`: `PATCH /rest/v1/user_data?user_id=eq.{id}&rev=eq.{n}` `{rev:n+1, data}` with `Prefer: return=representation`, empty array → `false`.
- `pub async fn ai_review(session: &Session, body: &str) -> Result<String, String>` → `POST /functions/v1/ai-review`, 180 s timeout, returns body text whatever the status (so `ai::parse_response` reports `error.message`).
- Non-2xx auth replies go through `auth_error_message`; network errors → "Couldn't reach Runway's server. Check your internet connection."

**Interfaces — Produces (`auth.rs`):**
- `pub const SESSION_FILE: &str = "session.json"; pub const OWNER_FILE: &str = "data-owner.json";`
- `pub fn load(dir: &Path) -> Option<Session>`, `pub fn save(dir: &Path, s: &Session) -> Result<(), String>` (via `write_private`, moved to a shared `files.rs` or kept in `lib.rs` as `pub(crate)`), `pub fn clear(dir: &Path) -> Result<(), String>`.
- `pub async fn current(dir: &Path) -> Result<Session, String>` — loads; `SESSION_ENDED` if none; refreshes when `needs_refresh`; on `RefreshFailure::SessionEnded` deletes `session.json` (not the owner file or data) and returns `SESSION_ENDED`; on `Offline` returns the stale session (the following request will fail with the network message).
- `pub fn claim(dir: &Path, user_id: &str) -> Result<bool /* wiped */, String>` — owner file has a different id → `persist::remove_all` + remove `sync-base.json`, then write owner; same id → no-op `false`; no file → write owner, `false`.

- [ ] **Step 1:** Unit test in `auth.rs`: `claim_wipes_only_for_a_different_owner` using a temp dir: save data via `persist::save` + a `sync-base.json`; `claim(dir,"a")` → `false`, data kept; `claim(dir,"a")` → `false`; `claim(dir,"b")` → `true`, data and base gone, owner file now `"b"`.
- [ ] **Step 2:** Unit test `session_round_trip_and_clear`: `save` then `load` equals; `clear` → `load` is `None`; on unix the file mode is `0o600`.
- [ ] **Step 3:** `cargo test -p runway auth::` → fail; implement; → pass.
- [ ] **Step 4:** Implement `supabase.rs` (one shared `reqwest::Client` with a 30 s timeout; `ai_review` uses its own 180 s). `cargo check -p runway` and `cargo clippy -p runway` clean.

---

### Task 4: Tauri commands: auth, OAuth, sync, AI; remove Neon and key commands

**Files:**
- Create: `src-tauri/src/oauth.rs`
- Modify: `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml` (remove `tokio-postgres`, `tokio-postgres-rustls`, `rustls`, `webpki-roots`, `dotenvy` if unused), `src-tauri/capabilities/default.json` (no change needed unless opener requires `opener:default` — it is called from Rust, so not required)
- Delete: `src-tauri/src/cloud.rs`

**Interfaces — Consumes:** Tasks 1 and 3.

**Interfaces — Produces (Tauri commands; JS arg names camelCase):**
- `auth_status() -> AuthStatus { signed_in: bool, user: Option<User> }` — reads `session.json` only, no network.
- `auth_sign_in(email, password) -> AuthResult`, `auth_sign_up(email, password, name) -> ()`, `auth_verify_signup(email, code) -> AuthResult`, `auth_reset_request(email) -> ()`, `auth_reset_confirm(email, code, newPassword) -> AuthResult` (verify `recovery`, then `set_password`).
- `auth_oauth(provider: String) -> Option<AuthResult>` — desktop: completes the whole flow and returns `Some`; Android: opens the browser and returns `None` (completion arrives via `auth_oauth_finish`).
- `auth_oauth_finish(url: String) -> AuthResult` (Android) — parses callback, exchanges with the stored verifier.
- `auth_oauth_cancel()` — desktop: stops a waiting listener (it then returns `CANCELLED`).
- `AuthResult { user: User, wiped: bool }` — every successful sign-in saves the session and calls `auth::claim`.
- `auth_sign_out()` — `supabase::sign_out` best effort, then removes `session.json`, `data-owner.json`, `sync-base.json`, and `persist::remove_all`.
- `sync_read() -> SyncRead { data, rev, base }` and `sync_commit(json, writeShared, rev) -> bool` — same shapes as today, now via `auth::current` + `supabase::{read_data, write_data}`.
- `ai_review(body) -> String` — via `auth::current` + `supabase::ai_review`.
- Removed: `ai_status`, `set_ai_key`, `sync_status`, `sync_check`, `sync_enable`, `sync_disable`.
- Startup cleanup in `run()` setup hook: delete `sync-link.json`, `openai.env`, and (only if `data-owner.json` is absent) `sync-base.json`.

**`oauth.rs` (desktop, `#[cfg(desktop)]`):** bind `tokio::net::TcpListener` on `127.0.0.1:0`; build `authorize_url` with that port; open it with `tauri_plugin_opener::OpenerExt::opener().open_url`; `tokio::select!` over: accept loop (read request line, `parse_callback` on its target, answer `200 text/html` "You're signed in to Runway. You can close this tab." or the error text, ignore `/favicon.ico`), a 5-minute `tokio::time::sleep`, and a cancel `tokio::sync::Notify` held in Tauri state → `CANCELLED`. Only one flow at a time: a new `auth_oauth` cancels the previous one. Android (`#[cfg(mobile)]`): store the verifier in `Mutex<Option<String>>` state, open the URL with redirect `app.runway.budget://auth/callback`.

- [ ] **Step 1:** Test in `oauth.rs`: `listener_returns_code_from_browser_request` — start the listener helper `wait_for_code(listener, cancel) -> Result<String,String>` on port 0, connect with `tokio::net::TcpStream`, write `GET /auth/callback?code=abc HTTP/1.1\r\nHost: x\r\n\r\n`, assert `Ok("abc")` and that the response starts with `HTTP/1.1 200`. Second test `cancel_ends_the_wait` → `Err(CANCELLED)`.
- [ ] **Step 2:** `cargo test -p runway oauth::` → fail; implement; → pass.
- [ ] **Step 3:** Rewrite `lib.rs` commands as above; register `tauri_plugin_opener::init()`; delete `cloud.rs` and the removed commands; drop unused deps.
- [ ] **Step 4:** `cargo test -p runway`, `cargo clippy -p runway` clean.

---

### Task 5: UI: sign-in screen, gating, first sync, Account settings, Suggestions

**Files:**
- Create: `ui/src/pages/sign_in.rs`
- Modify: `ui/src/bridge.rs`, `ui/src/store.rs`, `ui/src/main.rs`, `ui/src/pages/mod.rs`, `ui/src/pages/settings.rs`, `ui/src/pages/suggestions.rs`, `ui/assets/main.css`, `ui/src/components/icons.rs` (Google/Facebook/Discord marks as simple single-color SVG glyphs, or letter badges if icons are not wanted)

**Interfaces — Consumes:** Task 4 commands; Task 1 `FirstSync`, `first_sync`, `SESSION_ENDED`, `CANCELLED`, `User`, `AppData::has_user_data`.

**Interfaces — Produces:**
- `bridge`: `AuthStatus`, `AuthResult` (mirrors), `auth_status() -> Option<AuthStatus>` (`None` outside Tauri), `auth_sign_in`, `auth_sign_up`, `auth_verify_signup`, `auth_reset_request`, `auth_reset_confirm`, `auth_oauth(provider) -> Result<Option<AuthResult>, String>`, `auth_oauth_finish(url)`, `auth_oauth_cancel()`, `auth_sign_out()`; `on_auth_callback(f: impl FnMut(String) + 'static)` that installs `window.runwayAuthCallback` (a `Closure` leaked with `forget`). Remove `ai_status`, `set_ai_key`, `sync_status`, `sync_check`, `sync_enable`, `sync_disable`, `SyncStatus`, `SyncCheck`, `AiStatus`.
- `Store`: replace `sync: Signal<Option<SyncStatus>>` and `ai_status` with `auth: Signal<Option<bridge::AuthStatus>>` (`None` = not checked yet or browser preview) and `pending_choice: Signal<Option<String>>` (the account's JSON while waiting on `FirstSync::Ask`); `signed_in(&self) -> bool` replaces `sync_on`; `after_sign_in(self, result: AuthResult)` — if `wiped` set data to default; then `sync_read`; decide with `first_sync(local.has_user_data(), remote.has_user_data())`: UseLocal → `sync_now()`; UseAccount → `replace(remote)`; Ask → store the remote JSON in `pending_choice`. `sign_out(self)` — final `sync_round`; on error ask via confirm "Your latest changes haven't reached your account. Sign out anyway and lose them?"; then `auth_sign_out`, data to default (without saving), `auth` to signed-out. Any command error equal to `SESSION_ENDED` sets `auth` to signed-out (in `sync_now` and `request_ai_review`).
- `ConfirmAction::SignOut` and `ConfirmAction::SignOutUnsynced` added.

**`App` order (`main.rs`):** `Loading` → if `auth` is `Some(signed_in: false)` → `SignIn {}` → if `pending_choice` is `Some` → `FirstSyncChoice {}` (in `sign_in.rs`) → not onboarded → `Onboarding` → `Shell`. Browser preview (`auth == None` after load) skips straight to the existing flow. Load hook: load data, then `auth_status`, then if signed in `sync_now()`. Periodic sync condition uses `signed_in()`.

**SignIn screen copy** (spec sketch): wordmark "Runway", tagline "Your budget, on every device.", buttons "Continue with Google" / "Continue with Facebook" / "Continue with Discord", divider "or", Email / Password, "Sign in", links "Create an account" · "Forgot password?". Modes: `SignIn`, `Create { step: Details | Code }` (name, email, password, repeat → "We emailed a 6-digit code to {email}." + code field + "Confirm"), `Reset { step: Email | Code }` (email → code + new password + repeat → "Set password"), `Waiting` ("Finish signing in in your browser…" + "Cancel"). Mismatched passwords: "The two passwords don't match." Errors shown with the existing `form-error` pattern.

**FirstSyncChoice copy:** "This account already has Runway data from another device, and this device has data too." Buttons "Combine both" (→ `sync_now()` with no base: merge) and "Use only my account's data" (→ `replace(remote)`), hint "Combine keeps everything from both. Using only your account's data replaces what's on this device."

**Settings:** delete `SyncSection`, `PendingLink`, `AiKeySection`; add `AccountSection`: "Signed in as {name or email}" + "with {Google|Facebook|Discord|email}", sync line ("Synced across your devices." or the `sync_error` with "Couldn't sync: … Your changes are saved on this device."), buttons "Sync now" and "Sign out" (danger-text, confirm "Sign out?" / "Runway removes your data from this device. It stays in your account." / "Sign out"). In the browser preview the section says "Accounts work in the desktop and phone apps."

**Suggestions:** button shown when `store.signed_in()`; remove the `status`/`checked` logic and the `OPENAI_API_KEY` hint; idle hint "Sends your monthly totals, card, debit, goal and subscription figures to OpenAI. Transaction notes stay on your device."; preview text "AI review works in the desktop and phone apps."; `request_ai_review` uses `ai::DEFAULT_MODEL` for the body (the function overrides it).

- [ ] **Step 1:** Implement bridge + store changes; `cargo check -p runway-ui --target wasm32-unknown-unknown` → compiles.
- [ ] **Step 2:** Implement `sign_in.rs`, `main.rs` gating, Settings and Suggestions; CSS for `.sign-in` (centered card, max-width 400px, full-width provider buttons, works at 760px and below).
- [ ] **Step 3:** `cargo clippy -p runway-ui --target wasm32-unknown-unknown` clean; `grep -rn "passphrase\|set_ai_key\|sync_enable\|OPENAI_API_KEY" ui/src src-tauri/src` → no hits.
- [ ] **Step 4: Browser preview check:** `dx serve -p runway-ui --platform web --port 1420 --open false`; with Playwright confirm the app opens to onboarding/Overview without a sign-in screen, Settings shows "Accounts work in the desktop and phone apps.", Suggestions shows no AI button.

---

### Task 6: Android deep link, docs, end-to-end check

**Files:**
- Modify: `src-tauri/gen/android/app/src/main/AndroidManifest.xml` (second `<intent-filter>` on `MainActivity`: `VIEW`, `DEFAULT`, `BROWSABLE`, `<data android:scheme="app.runway.budget" android:host="auth" android:path="/callback"/>`), `src-tauri/gen/android/app/src/main/java/app/runway/budget/MainActivity.kt` (keep a `webView` reference; override `onNewIntent` (and check `intent` in `onWebViewCreate` for a cold start) — when `intent.data` starts with `app.runway.budget://auth/callback`, `webView.evaluateJavascript("window.runwayAuthCallback && window.runwayAuthCallback(${JSONObject.quote(url)})", null)`), `README.md` (replace Neon sync and OpenAI key sections with "Accounts and sync (Supabase)": project linkage, `npx supabase db push`, `functions deploy ai-review --no-verify-jwt`, secrets `OPENAI_API_KEY`/`ALLOWED_EMAILS`/optional `OPENAI_MODEL`, redirect URLs, the note that same-email identities share one account), `.env.example` (drop `OPENAI_API_KEY`; optional `SUPABASE_URL`/`SUPABASE_PUBLISHABLE_KEY` overrides), `CLAUDE.md` (replace `ai.rs` key notes, `sync.rs`/`vault.rs`/`cloud.rs` sync description and Tauri command list with the new auth/sync/AI flow; keep `vault.rs` noted as unused if kept).

- [ ] **Step 1:** Android edits; on sign-in screen Back must leave the app (no `.nav-item` present → `moveTaskToBack`) — confirm by reading `BACK_JS`, no change expected.
- [ ] **Step 2:** `npm run android:apk -- --target x86_64` (with the env vars from CLAUDE.md) builds.
- [ ] **Step 3: Desktop end-to-end** (`npm run dev`), owner at the keyboard for provider logins:
  - email: create account → code email → confirm → onboarding;
  - sign out → data gone from device; sign in again → account data returns;
  - Google, Facebook, Discord each reach the app; the browser tab shows "You're signed in to Runway.";
  - Cancel while waiting → "Sign-in was cancelled.";
  - Suggestions → "Review my month" returns a review (requires `ALLOWED_EMAILS` set);
  - restart with network off → app opens to data, sync error shown, still signed in.
- [ ] **Step 4: Android end-to-end** on the `runway` emulator: Google sign-in returns to the app via the deep link; data from desktop appears.
- [ ] **Step 5:** Full suite: `cargo test -p finance-core`, `cargo test -p runway`, clippy on all three crates.
