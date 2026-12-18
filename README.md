# Runway

A desktop budget tracker for Windows and Linux. Tell it your monthly take-home
pay, log what you spend, and it shows how much you can still spend today, warns
you when spending runs ahead of the month, and suggests where to cut back.

Built with [Tauri 2](https://tauri.app) (desktop shell) and
[Dioxus 0.7](https://dioxuslabs.com) (UI, compiled to WebAssembly).

## Features

- **Daily allowance:** what's left of your plan divided by the days left in the month.
- **Month pace:** the share of your plan you've spent compared with where the plan
  expects you to be today. Big one-off payments like rent count on the day you pay them.
- **Charts:** day-to-day spending against your daily plan, a running total against
  an even pace, a category breakdown, and six months of income vs spending. Every
  chart has a table view.
- **Budgets:** a 50/30/20 split (needs / wants / savings goal) and a limit per
  category. "Suggest budgets" works out limits from your pay and recent spending.
- **Credit cards:** each card's limit, statement day, due date and interest rate.
  Mark which card paid for an expense; Runway tracks what you owe, how much of the
  limit you've used (aim for under 30%), the statement to pay before each due date,
  and missed payments. Paying the card doesn't count as spending twice.
- **Savings:** savings accounts with deposits and withdrawals, and a reminder to move
  your savings goal out early in the month.
- **Goals:** things to save for, with an optional date. Runway shows progress, the
  amount to put aside each month, whether you're on track, and whether your savings
  goal is big enough to cover all your goals.
- **Suggestions:** warnings when you've spent more than you earn, are on course to
  overspend, go over a category limit, let wants creep above their share, or rack up
  lots of small purchases; card bills due soon or overdue, cards near their limit,
  card bills bigger than the pay you have left, and goals falling behind. Also shows
  an emergency-fund target.
- All amounts are in Philippine pesos (₱).
- Light and dark themes (or follow the system), a layout that adapts to any window
  size, keyboard support (Ctrl/Cmd+N adds an expense), and undo when you delete.
- Data stays on your computer in one JSON file, with an automatic backup.

## Project layout

```
crates/finance-core/   Money math, monthly analysis, budgets, cards, savings, goals, suggestions, storage (unit tested)
ui/                    Dioxus frontend (WebAssembly)
src-tauri/             Tauri shell: window + load/save commands
```

## Setup

You need Rust (stable), Node.js (for the Tauri CLI), the Dioxus CLI and the WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version 0.7.10 --locked   # or download a `dx` binary from the Dioxus releases page
npm install
```

**Linux (Debian/Ubuntu)** also needs the WebKitGTK development packages:

```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev pkg-config
```

**Windows** needs the Microsoft C++ Build Tools ("Desktop development with C++")
and WebView2, which ships with Windows 10 and 11.

## Run and build

```sh
npm run dev      # desktop app with live reload
npm run build    # installers in target/release/bundle/ (.deb/.rpm/.AppImage on Linux, .msi/.exe on Windows)
cargo test -p finance-core
```

To preview only the UI in a browser (data goes to `localStorage`):

```sh
dx serve -p runway-ui --platform web --port 1420
```

Build each platform's installer on that platform. Tauri doesn't cross-compile
installers.

## Where data is stored

`runway-data.json` (plus `runway-data.backup.json`) lives in the app data folder:

- Linux: `~/.local/share/app.runway.budget/`
- Windows: `%APPDATA%\app.runway.budget\`

Settings shows the exact path.
