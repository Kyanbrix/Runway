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
- `subscriptions.rs`: recurring monthly charges.
  - `sync_subscriptions(today)` records each due charge as an ordinary `Expense` with `Transaction.subscription = Some(id)`.
  - `last_charged` (a `YearMonth`) makes it charge each month at most once, so a deleted charge isn't recreated.
  - The UI calls it on load, when the date changes, and after editing a subscription.
  - `upcoming_charges` feeds `MonthSummary.upcoming_daily`: charges still to come are set aside from the daily allowance and the even-pace curve.
  - Recorded subscription charges count as fixed payments (`large_daily`), not day-to-day spending.
- `insights.rs`: rule-based suggestions (`generate`). Card and goal rules only fire for the current month. Each insight may carry an `InsightAction` that the UI maps to navigation or a form.
- `ai.rs`: optional AI review on the Suggestions page (OpenAI Responses API, structured JSON output).
  - `snapshot` sends figures only (totals, categories, cards, debit, goals, subscriptions, rule alerts), never transaction notes. `request_body` holds the instructions; `parse_response` turns the reply into an `AiReview`, saved as `AppData.ai_review` so a review isn't re-bought on every launch.
  - The HTTP call lives in `src-tauri` (`ai_status`, `ai_review` commands), so the key never reaches the web view. Key and optional `OPENAI_MODEL` come from the environment (the repo `.env` during `npm run dev`) or `openai.env` in the app-data dir. Default model: `ai::DEFAULT_MODEL` (`gpt-6.2-sol`).
  - The UI runs the request with `spawn_forever` (`Store::request_ai_review`) so leaving the page doesn't drop a paid answer. In the browser preview the button is hidden.
- `sync.rs`: `merge(base, local, remote)`, a three-way merge per item id for devices sharing one copy. `base` is the last shared version this device saw.
  - One-sided changes win; both-sided changes keep this device's; deletions stick unless the other side edited the item.
  - New items that got the same id on both devices are both kept, and this device's are renumbered (`remap_id` updates every reference, so add new reference fields there).
  - Subscription charges recorded on both devices for one month collapse into one.
- `vault.rs`: encryption for the synced copy. Argon2id turns the passphrase plus a salt into a key; data is sealed with XChaCha20-Poly1305 as `nonce || ciphertext`. Callers pass random salts and nonces, so the crate needs no RNG and still builds for wasm.
- `persist.rs`: atomic save (tmp file + rename) that keeps a backup of the previous good file. On load it falls back to the backup.
- `sample.rs`: deterministic sample data (seeded LCG) covering cards, savings and goals.

**UI (`ui/src`).**
- `store.rs`: `Store` is a `Copy` struct of `Signal`s, provided via context (`use_store()`).
  - `store.update(|d| ...)` mutates `AppData` and saves.
  - `persist` and `notify` use `spawn_forever` on purpose. With component-scoped `spawn`, saves were lost when the calling screen (e.g. onboarding) unmounted.
- Modals are driven by store state:
  - `Editor` (`New(kind)`, `Transfer { kind, account, goal }`, `Edit(id)`) opens the single transaction form, `TxForm` in `components/widgets.rs`;
  - `ConfirmAction` drives the confirm dialog.
- Pages come from `Page` / `Page::ALL`. Adding a page means touching four places:
  1. `label`/`short_label` in `store.rs`;
  2. `icon_for` in `main.rs`;
  3. the route match in `main.rs`;
  4. `pages/mod.rs`.
- `bridge.rs` calls Tauri through `window.__TAURI__.core.invoke` (`withGlobalTauri: true`). Outside Tauri it falls back to `localStorage` key `runway-data`, which is what makes the `dx serve` browser preview work. The desktop app and the browser preview therefore keep separate data.
- `components/charts.rs`: hand-written SVG charts with table views and tooltips.

**Tauri (`src-tauri`).**
- Commands: `load_data`, `save_data`, `data_location` (via `finance_core::persist` in the OS app-data dir, identifier `app.runway.budget`), `ai_status`, `ai_review`, `set_ai_key`, and the `sync_*` commands.
- Sync (`cloud.rs`) keeps one encrypted row in the user's own Postgres (Neon), table `runway_sync`:
  - The row holds `salt`, `verifier` (catches a wrong passphrase), sealed `data`, and `rev`.
  - A write only lands if `rev` is unchanged (`UPDATE ... WHERE rev = $read`). The loser's `sync_commit` returns `false`, and the UI runs another round.
  - The device-local files are `sync-link.json` (connection string, salt and derived key; never the passphrase; mode 600) and `sync-base.json` (the base).
  - TLS uses rustls with ring and webpki-roots. aws-lc would need extra tools for Android.
  - Addresses are tried IPv4 first, one by one, so a real database error isn't hidden behind an unreachable IPv6 address.
  - TLS is required for anything but localhost.
  - Tests: `RUNWAY_TEST_DATABASE_URL=... cargo test -p runway` runs against a real database (it drops `runway_sync`); `cargo test -p runway -- --ignored` checks TLS against Neon's proxy.
- The UI drives sync (`Store::sync_now`). One round runs at a time, and it reruns if data changed meanwhile or the write lost a race. `persist` always saves locally first. It syncs on load, after changes, when the app comes back into view, and every 10 minutes, no more often, so Neon's free compute can sleep.
- Tauri expects camelCase argument names from JS (`writeShared` for `write_shared`); `bridge::call` passes a JSON object.
- Android (`src-tauri/gen/android`, committed): `MainActivity.kt` applies window insets (the app is edge-to-edge), maps Back to "close dialog, then Overview, then leave" (it clicks `.dialog .dialog-head .icon-btn`, else the first `.nav-item`), and exposes `window.RunwayAndroid.setTheme` for bar colors. Keep its `@JavascriptInterface` methods in `proguard-rules.pro`. Release signing reads `keystore.properties` (gitignored) pointing at `~/.android/runway-release.jks`; updates must be signed with the same key.
- `tauri.conf.json` runs `dx serve` / `dx build` as before-commands and serves `target/dx/runway-ui/release/web/public`.

## Gotchas

- The CSP must keep `'unsafe-eval'` in `script-src`. Dioxus web uses `new Function`, and a stricter CSP blanks the app.
- The main content element is `id="content"`, not `main`, because Dioxus mounts at `#main`.
- Styling lives in one file, `ui/assets/main.css`:
  - light and dark themes come from `data-theme` on `<html>`;
  - chart series use the `series-1..8` slot classes;
  - status colors (`--good/--warning/--serious/--critical`) are reserved for state;
  - `tabular-nums` is applied only to `.data-table .num`, because the font's tabular commas look wide elsewhere.
- Breakpoints are 1100, 860 and 760px. At 760px and below the sidebar becomes a bottom tab bar that uses `short_label`.
- `dx serve` hot-reloads and resets the page on every rebuild. Expect that when driving the preview with Playwright.
