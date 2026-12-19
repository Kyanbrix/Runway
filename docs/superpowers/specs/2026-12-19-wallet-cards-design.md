# Wallet-style Cards & savings page — design (short)

**Intent.** The Cards & savings page looks like a grid of form boxes. The owner wants it
to feel like Google Wallet: a row of card faces you swipe through, and under the
selected card everything about it (balance, bills, actions, its transactions).

**Decided with the owner.**
- One row holds every account: debit cards, then credit cards, then savings.
- Card faces look like real cards, each with its own colour (picked automatically,
  changeable in the edit form). Credit: owed + thin usage bar; debit: available;
  savings: balance. Overdue cards get a red badge on the face.
- Phones: swipe, the next card peeks in, dots under the row. Wide screens: the
  same row with arrow buttons and Left/Right keys; clicking a card selects it.
  The last tile is "Add" (debit, credit or savings).
- Under the selected card: main action (Pay bill / Put in, Take out / Update
  balance), its details (today's tile contents), its last 10 transactions with
  "See all" opening Transactions filtered to that card, then Edit and Remove.
- The top totals shrink to one compact line; the "can your debit cards pay the
  bills" note stays above the row.

**Approaches considered.** (1) CSS scroll-snap row with selection read from the
scroll position (chosen: native swipe feel, momentum, no gesture code).
(2) A transform-based carousel with pointer-gesture handling (more control, but
re-implements momentum and fights Android WebView scrolling). (3) Tabs of card
names (not wallet-like).

**My calls.**
- Colour is a new `color_slot: Option<u8>` on each account (`#[serde(default)]`);
  `None` means automatic by position. 8 finishes, defined in CSS.
- Wallet order, effective colour and per-account transactions are computed in
  `finance_core::wallet` (tested); the page only renders.
- Selection follows the scroll only on narrow screens (≤760px), where one card
  fills the row; on wide screens selection changes by click, arrows or keys.
