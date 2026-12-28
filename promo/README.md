# promo

The pictures for the readme and other places, as small web pages made from shared parts.
Open `promo/index.html` in a browser to see them all. There is nothing to build or install.

    python3 promo/render.py          # render every asset to its PNG or JPG, at twice its size
    python3 promo/render.py tile     # only those with "tile" in their name

Rendering needs Chrome (`CHROME=/path/to/chrome` names another binary), macOS for the `.jpg`
ones, and a network connection: the font comes from Fontshare, as on the site.

| File | What it is |
|---|---|
| `assets.js` | the list of assets (page, size, output file) and the tiles' pictures and words. Plain JSON after `PROMO =`: no comments, no trailing commas |
| `hero.html`, `tile.html` | the compositions: one fixed-size `.comp` box each |
| `parts/line.js` | the wordmark, the wave line and the neon line they are drawn with |
| `parts/shot.js` | a cropped piece of a screenshot |
| `parts/base.css` | colours, type, the background's stripes, the quote |
| `shots/` | screenshots used only here; the others come from `site/shots/` |

**Change a tile.** Edit its entry in `assets.js`: `crop` is x, y, width, height in the picture's
own pixels, and two `shots` are stacked. Render, then copy the table's markup from the foot of the
index page into the readme if the words changed.

**Add an asset.** Make a page like `hero.html` (a `.comp` with a width and height, the parts it
needs), add it to `assets` in `assets.js` with the same size, and render.

**A new screenshot.** The app draws one without opening a window; the scenes and steps are listed
at the top of `apps/tangents/src/look.rs`:

    ./target/release/tangents --screenshot out.png plain size=1440x900 msg=theme:dark
