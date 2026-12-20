# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Runway is a personal budgeting desktop app (Windows/Linux): a Tauri 2 shell around a Dioxus 0.7 **web** (WASM) frontend, with all finance logic in a pure Rust crate. Amounts are Philippine pesos only.

## Commands

```sh
cargo test -p finance-core                                   # all logic tests
cargo test -p finance-core accounts::tests::due_dates_roll_forward   # one test (module path filter)
cargo clippy -p finance-core --all-targets
cargo clippy -p runway-ui --target wasm32-unknown-unknown    # UI only compiles for wasm
cargo check  -p runway-ui --target wasm32-unknown-unknown
cargo run -p finance-core --example sample_report            # prints sample-month summaries + insights (for tuning rules)
cargo run -p finance-core --example ai_request -- body       # AI request body for sample data (pipe a reply into `-- parse`)

dx serve -p runway-ui --platform web --port 1420 --open false   # browser preview at localhost:1420, hot reloads
npm run dev            # desktop window (Tauri runs the dx serve above itself)
npm run build:linux    # release .deb + .AppImage in target/release/bundle/
npm run build          # all bundle targets for the current OS (Windows installers must be built on Windows)
npm run android:apk    # signed release APK for phones (arm64) in src-tauri/gen/android/app/build/outputs/apk/
```

Android builds need `ANDROID_HOME=~/Android/Sdk`, `NDK_HOME=$ANDROID_HOME/ndk/<version>` and `JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64`. An emulator AVD named `runway` exists (`$ANDROID_HOME/emulator/emulator -avd runway`); add `--target x86_64` to the APK build to run on it.

Toolchain requirements:
- The Dioxus CLI must match the `dioxus` crate version exactly: both are **0.7.10**, and `dx` lives in `~/.local/bin`. A mismatched `dx` (e.g. 0.7.12) fails the build. Don't run `dx self-update`.
- You need `rustup target add wasm32-unknown-unknown`.
- On Linux, Tauri needs `libwebkit2gtk-4.1-dev build-essential pkg-config libxdo-dev libssl-dev librsvg2-dev`.
- The `runway` (src-tauri) crate can't be checked or built without those system libraries.

## Architecture

Cargo workspace (edition 2024): `crates/finance-core` (lib), `ui` (package `runway-ui`), `src-tauri` (package `runway`, lib `runway_lib`).

**finance-core holds all the logic, and tests live there.** The UI and Tauri layers stay thin.
- `model.rs`: `AppData` (the whole persisted state).
  - Every mutation goes through an `AppData` method returning `Result<_, DataError>`: `add_transaction`, `add_card`, `delete_savings`, `add_goal`, and so on.
  - Ids for every entity come from one shared `next_id`.
  - `normalize()` runs after load. It repairs ids and drops orphaned references.
- Persistence is JSON with `SCHEMA_VERSION`. **New fields must be `#[serde(default)]`** so older data files keep loading. There is a test for this: `old_files_without_accounts_still_load`.
- Money is `i64` cents everywhere. Format it with `finance_core::PESO` (`format`, `format_whole`, `format_compact`) and parse input with `parse_amount`.
- Transactions use `TxKind`. `Expense`/`Income` are real money flow. `CardPayment`, `SavingsDeposit` and `SavingsWithdrawal` are **transfers**: they never count as spending or income in analysis.
  - `Transaction.account` means different things per kind:
    - for expenses, the card used (`None` = cash or debit);
    - for card payments, the card paid;
    - for savings moves, the savings account.
  - `Transaction.debit` is the debit card involved (see `debit.rs`); deleting one turns its transactions into cash.
  - `Transaction.goal` is only valid on savings moves.
- `analysis.rs`: `MonthSummary::compute(data, month, today)` is the hub every page and insight reads.
  - Pace math treats "large" payments (≥20% of the monthly plan, e.g. rent) as commitments on the day paid, not as daily spending. Otherwise every month looks over pace.
- `accounts.rs`: credit-card statement and due-date math, utilization, overdue detection. If no statement day is set, the statement is assumed to close 21 days before the due date.
  - A card added between a billing date and that bill's due date stores `opening_billed`: how much of `opening_balance` was on that bill (`None` = all, for older data). The rest lands on the next bill as `Bill.from_before`. The card form asks for it (`bill_waiting_on`).
  - `CardStatus.next_due` skips to the next due date once a closed statement is fully paid.
- `goals.rs`: goal progress, the monthly amount needed, and on-track state.
- `debit.rs`: debit cards (`AppData.debit_accounts`), i.e. money the user actually has.
  - `Transaction.debit` is the debit card money left (expense, card payment, savings deposit) or entered (income, savings withdrawal). A credit-card expense never has one; `valid_debit` and `normalize` enforce that.
  - The balance is anchored: `balance` as of `balance_date`, plus flows after it (same-day transactions count only if `id >= balance_from_id`), plus salary on `paydays`. "Update balance" (`set_debit_balance`) re-anchors to the bank's figure.
  - Paydays (max two, e.g. 15th/30th) split `settings.salary`; only one account carries them.
  - `insights.rs` compares debit balances by the last due date with card bills due within 14 days.
- `wallet.rs`: the Cards & savings page's wallet. `wallet(data)` lists every account in one row (debit, credit, savings) with its colour; `account_transactions(data, id)` is what touched one account, newest first. Each account has `color_slot` (0..`WALLET_COLORS`, the `finish-N` CSS classes); `assign_wallet_colors` gives new accounts, and on load older ones, the least-used colour.
- `subscriptions.rs`: recurring monthly charges.
  - `sync_subscriptions(today)` records each due charge as an ordinary `Expense` with `Transaction.subscription = Some(id)`.
  - `last_charged` (a `YearMonth`) makes it charge each month at most once, so a deleted charge isn't recreated.
  - The UI calls it on load, when the date changes, and after editing a subscription.
  - `upcoming_charges` feeds `MonthSummary.upcoming_daily`: charges still to come are set aside from the daily allowance and the even-pace curve.
  - Recorded subscription charges count as fixed payments (`large_daily`), not day-to-day spending.
  - `subscription_reminders(now, horizon_days)` lists phone reminders: `REMINDER_DAYS` (3) before each charge at `REMINDER_HOUR` (9:00 local), only ones still ahead of `now`, with ids stable per subscription and month. `settings.sub_reminders` (default on) turns them off. The UI (`Store::reschedule_reminders`, an effect in `main.rs`) hands the list to Tauri `reminders_schedule` whenever it changes; `src-tauri/src/reminders.rs` cancels the ones it scheduled last time (ids kept in `reminders.json` in the app-data dir; the plugin's `cancel_all` crashes on Android) and schedules the new list with `tauri-plugin-notification` (Android only; desktop no-ops). A tapped reminder calls `window.runwayOpenPage('subscriptions')`.
- `installments.rs`: credit-card installment plans (`AppData.installments`), e.g. a phone on 12 months at 0%.
  - Total = `price + price * addon_bps * months / 10_000` (`addon_bps` is a monthly add-on rate); the last portion takes the rounding remainder.
  - Portion k is on the bill due in `first_due + (k-1)` months and is recorded on that bill's `statement_close` as an ordinary `Expense` on the card with `Transaction.installment = Some(id)` (`sync_installments(today)`, called next to `sync_subscriptions`). `billed` counts portions on bills (ones billed before Runway knew the plan plus recorded ones), so a deleted portion isn't recreated.
  - Only the monthly portion counts as spending (a fixed payment in `large_daily`; unrecorded ones in `upcoming_daily`). The unbilled rest is `CardStatus.on_installment` and reduces `available`/`utilization`.
  - Edits change portions not billed yet; the purchase date moves the schedule only while `billed == 0`. `pay_off_installment` records everything left as one charge today. Deleting a card deletes its plans.
  - Each installment transaction carries `installment_part`: `Portion(k)` or `PayOff { from }`. Sync keeps the highest `billed`, collapses the same part recorded on both devices, and when a plan was paid off keeps the earliest-starting payoff and drops portions at or after its `from` (recorded on the other device meanwhile).
  - UI: `components/installments.rs` (list under a credit card's details, add/edit dialog).
- `fx.rs`: the Currency page's exchange rates (the one place amounts aren't pesos; `f64`, never stored in `AppData`).
  - `CURRENCIES` lists what the page offers (code, name, minor units, symbol, flag file). The 30 with `frankfurter: true` have ECB rates with history (Frankfurter, `api.frankfurter.dev/v1`); a pair uses it only when both sides have it (`source_for`), else open.er-api's peso table (`ERAPI_URL`, today only) as a cross rate `rates[to] / rates[from]`.
  - Parsers, URL builders, `format_amount` / `format_grouped` / `format_rate` (by minor units), `with_markup` (the peso side gets the bank's %), `series_stats`, and `FxCache` / `load_cache` (garbage gives defaults).
- `insights.rs`: rule-based alerts (`generate`), sent to the AI as part of its snapshot (no page shows them directly). Card and goal rules only fire for the current month.
- `ai.rs`: the AI chat on the AI assistant page (`pages/assistant.rs`; OpenAI Responses API, plain-text replies).
  - `snapshot` sends figures only (totals, categories, cards, debit, goals, subscriptions, rule alerts), never transaction notes.
  - `chat_request(snapshot, history, model, cache_key)` puts the fixed instructions first, then the snapshot as the first input message, then the newest `MAX_CHAT_HISTORY` messages. The prefix stays byte-identical between turns, and `prompt_cache_key` is set, so OpenAI's prompt caching applies. `parse_chat_response` reads the reply; `reply_blocks` splits it into paragraphs and bullets for display. `starter_questions(data, today)` picks the four chips shown before the first message from this month's problems (overdue card, pace, over-budget category, goal behind, bills due, high utilization, subscriptions), padded with general questions.
  - The chat lives only in memory (`Store.ai_chat`, plus `ai_context`, which holds the snapshot taken at the first message and the cache key). It is never saved or synced, and is cleared on sign-out, on "Clear chat", and when the app closes. Old data files with an `ai_review` key still load (the field is ignored).
  - Requests go `bridge::ai_review` → Tauri `ai_review` → Edge Function `supabase/functions/ai-review`, which holds `OPENAI_API_KEY`, only answers emails in `ALLOWED_EMAILS`, and overrides `model` (`OPENAI_MODEL`, default `ai::DEFAULT_MODEL` = `gpt-6.2-sol`) and `store: false`. The UI sends with `spawn_forever` so leaving the page doesn't drop a paid answer. Hidden in the browser preview.
- `auth.rs`: pure sign-in helpers: `Session`/`User`, PKCE, `authorize_url`, `parse_callback`, `auth_error_message` wording, `refresh_failure_kind` (only a 400/401/403 refusal ends a session; no network keeps it), and `must_ask_first` (a sync round with no base stops and asks when both sides hold different data, unless the user chose to combine). `SESSION_ENDED` and `CANCELLED` are exact strings the UI compares against.
- `sync.rs`: `merge(base, local, remote)`, a three-way merge per item id for devices sharing one copy. `base` is the last shared version this device saw.
  - One-sided changes win; both-sided changes keep this device's; deletions stick unless the other side edited the item.
  - New items that got the same id on both devices are both kept, and this device's are renumbered (`remap_id` updates every reference, so add new reference fields there).
  - Subscription charges recorded on both devices for one month collapse into one.
  - Installment portions recorded on both devices collapse into one per (plan, `installment_part`).
- `persist.rs`: atomic save (tmp file + rename) that keeps a backup of the previous good file. On load it falls back to the backup. `remove_all` deletes both (sign-out).
- `sample.rs`: deterministic sample data (seeded LCG) covering cards, savings and goals.

**UI (`ui/src`).**
- `store.rs`: `Store` is a `Copy` struct of `Signal`s, provided via context (`use_store()`).
  - `store.update(|d| ...)` mutates `AppData` and saves.
  - `persist` and `notify` use `spawn_forever` on purpose. With component-scoped `spawn`, saves were lost when the calling screen (e.g. onboarding) unmounted.
- Modals are driven by store state:
  - `Editor` (`New(kind)`, `Transfer { kind, account, goal }`, `Edit(id)`) opens the single transaction form, `TxForm` in `components/widgets.rs`;
  - `ConfirmAction` drives the confirm dialog.
- Pages come from `Page` / `Page::ALL`. Adding a page means touching four places:
  1. `label`/`short_label` in `store.rs` (and `MORE_PAGES`/`note` in `components/more_sheet.rs` for pages under More);
  2. `icon_for` in `main.rs`;
  3. the route match in `main.rs`;
  4. `pages/mod.rs`.
- Sign-in is required in the apps: `App` shows `pages::sign_in::SignIn` while `store.auth` says signed out, then `FirstSyncChoice` while `store.pending_choice` is set (account and device both have data), then onboarding or the shell. The first-sync decision lives in `sync_round` (so no background sync can combine before the user answers; `sync_now` does nothing while `pending_choice` is set), and a device with nothing entered takes the account's data as is. `Store::after_sign_in` handles every successful sign-in; a command error equal to `SESSION_ENDED` sends the user back to sign-in (local data kept). Sign-out (Settings → Account) holds the sync slot, syncs until a round lands (any failure asks before discarding), then removes the data from the device; the server sign-out is `scope=local`, so other devices stay signed in. The browser preview has no accounts (`auth` stays `None`) and skips sign-in.
- `fx_client.rs` + `pages/currency.rs`: the Currency page (under More). Rates are fetched straight from the webview (`fetch_text`; both APIs allow CORS), not through Tauri. `localStorage` key `runway-fx` caches the er-api table until its `next_update`, Frankfurter's latest per pair for the day, and the last pair/amount/markup; it's per device and never synced. A failed fetch falls back to the cache and says "Offline". Flags are vendored SVGs in `ui/assets/flags/` (lipis/flag-icons, MIT, `LICENSE` beside them); adding a currency means adding its flag file and an arm in `flag_src`. The rate chart is `RateLine` in `charts.rs`.
- `bridge.rs` calls Tauri through `window.__TAURI__.core.invoke` (`withGlobalTauri: true`). Outside Tauri it falls back to `localStorage` key `runway-data`, which is what makes the `dx serve` browser preview work. The desktop app and the browser preview therefore keep separate data.
- `components/charts.rs`: hand-written SVG charts with table views and tooltips.

**Tauri (`src-tauri`).**
- Commands: `load_data`, `save_data`, `data_location` (via `finance_core::persist` in the OS app-data dir, identifier `app.runway.budget`), `auth_*` (status, sign in/up, reset link, OAuth start/finish/cancel, sign out), `sync_read`, `sync_commit`, `ai_review`, `reminders_available`, `reminders_schedule`.
- Everything remote is one Supabase project (`supabase.rs`; URL and publishable key are compiled in, overridable at build time with `SUPABASE_URL` / `SUPABASE_PUBLISHABLE_KEY`). Sign-in uses Supabase Auth: email + password (new accounts confirm via Supabase's default link email, since custom templates need custom SMTP; password reset asks for the new password, then emails a PKCE reset link (`auth::recover_request`) that returns through the same path as OAuth, after which the password is set), and Google/Facebook/Discord via PKCE.
  - Browser round trips (`oauth.rs`, `Start::Provider` or `Start::Recovery`): desktop opens the browser (opener plugin), or has Supabase email the reset link, and waits on a one-shot listener at `http://127.0.0.1:<port>/auth/callback` (5 minutes for sign-in, 20 for a reset; Cancel button). Android redirects to `app.runway.budget://auth/callback`; `MainActivity.kt` passes the link to `window.runwayAuthCallback`, and the UI calls `auth_oauth_finish`. Both redirect URLs must be in the project's allow-list (dashboard).
  - Session (`auth.rs`): `session.json` (mode 600) is refreshed a minute before expiry. `data-owner.json` records whose data is on the device; signing in as a different account removes the old data and sync base first (`claim`).
- Sync stores one row per account in table `user_data` (`supabase/migrations/`; row-level security, `user_id = auth.uid()`):
  - A write only lands if `rev` is unchanged (`PATCH ...?rev=eq.<read>`; a first insert that hits 409 lost the race). The loser's `sync_commit` returns `false`, and the UI runs another round.
  - `sync-base.json` is the base for the merge. A base without `data-owner.json` (left from the old Neon sync) is deleted at startup, as are `sync-link.json` and `openai.env`.
  - Don't run `supabase config push`: `supabase/config.jsonc` has no provider secrets, and a push could switch sign-in providers off. Change auth settings in the dashboard.
- The UI drives sync (`Store::sync_now`). One round runs at a time, and it reruns if data changed meanwhile or the write lost a race. `persist` always saves locally first. It syncs on load, after changes, when the app comes back into view, and every 10 minutes.
- Tauri expects camelCase argument names from JS (`writeShared` for `write_shared`); `bridge::call` passes a JSON object.
- Android (`src-tauri/gen/android`, committed): `MainActivity.kt` applies window insets (the app is edge-to-edge), maps Back to "close dialog, then Overview, then leave" (it clicks `.dialog .dialog-head .icon-btn`, else the first `.nav-item`), exposes `window.RunwayAndroid.setTheme` for bar colors, and delivers sign-in links (intent filter for `app.runway.budget://auth/callback`) to `window.runwayAuthCallback`. Keep its `@JavascriptInterface` methods in `proguard-rules.pro`. Release builds also drop resources nothing in Java/Kotlin refers to: one named only from Rust (like the reminder icon `res/drawable/ic_stat_runway.xml`, passed to the notification plugin by name) must be listed in `res/raw/keep.xml`. Release signing reads `keystore.properties` (gitignored) pointing at `~/.android/runway-release.jks`; updates must be signed with the same key.
- `tauri.conf.json` runs `dx serve` / `dx build` as before-commands and serves `target/dx/runway-ui/release/web/public`.

## Gotchas

- The CSP must keep `'unsafe-eval'` in `script-src`. Dioxus web uses `new Function`, and a stricter CSP blanks the app.
- The CSP's `connect-src` must list `https://api.frankfurter.dev https://open.er-api.com`, or the Currency page can't load rates in the app (the browser preview has no CSP, so it won't show there).
- The main content element is `id="content"`, not `main`, because Dioxus mounts at `#main`.
- Styling lives in one file, `ui/assets/main.css`:
  - light and dark themes come from `data-theme` on `<html>`;
  - chart series use the `series-1..8` slot classes;
  - status colors (`--good/--warning/--serious/--critical`) are reserved for state;
  - `tabular-nums` is applied only to `.data-table .num`, because the font's tabular commas look wide elsewhere.
- Breakpoints are 1100, 860 and 760px. At 760px and below the sidebar becomes a bottom tab bar that uses `short_label`.
- `dx serve` hot-reloads and resets the page on every rebuild. Expect that when driving the preview with Playwright.
