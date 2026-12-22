# The 3D leprechaun

`leprechaun.html` is the model and its moves. It draws one sprite sheet at a time, on the graphics card, in any browser with WebGL 2.

To change her, edit the file, open it with Playwright, and for each of `idle`, `sway`, `cheer`, `hat`, `toss`, `clover` and `coin`:

1. run `await sheet(name)` in the page;
2. screenshot `#out` with `omitBackground: true`;
3. save it as WebP (quality 86) in `ui/assets/leprechaun/`: `clover.webp` and `coin.webp`, and the moves as `idle.sheet` and so on. They're WebP too, but `dx` saves every `.webp` again without loss, five times the size.

Sheets have 8 frames a row, 240x296 each. If a move's frame count changes, change its rows and time in `ui/assets/main.css` (`.lep-move`). Every move starts and ends in the same pose, so any can follow another.
