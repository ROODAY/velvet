# Velvet brand sources

The owner's icon and mark. The SVGs have the C2PA `<metadata>` block and `xmlns:c2pa` attribute removed; the PNGs are re-saved with pixel data only.

| File | What | Used for |
| --- | --- | --- |
| `velvet-icon.svg` | Rounded dark tile (`#1E1533`) with the mark in `#A78BFA` and white at 55% | `apps/web/public/icon.svg` (copy, linked from `index.html`); geometry reference for the render script |
| `velvet-icon-1024.png` | The same, rasterised | Reference for the rounded icon (not shipped directly) |
| `velvet-icon-square-1024.png` | The same, unrounded | Reference for the square icon, used for iOS and the apple-touch icon |
| `velvet-mark.svg` | The mark alone on 36x36, accent `#7C3AED`, other rows `#17171C` at 40% | Geometry for the web top bar `Logo()` in `apps/web/src/app/TopBar.tsx` |

## Generated from the geometry

`tool/icons/render_icons.py` draws the mark at 4x and downsamples with LANCZOS (run it with [uv](https://docs.astral.sh/uv/), which installs the pinned Python and Pillow). It writes:

- Android `mipmap-*/ic_launcher.webp` (rounded tile, lossless) and `ic_launcher_foreground.webp` (mark in light colours on transparent, fitted to the 66 dp safe zone of the 108 dp canvas), and `values/ic_launcher_background.xml` (`#1E1533`);
- web `icon-192.png`, `icon-512.png`, `favicon.ico` (16, 32, 48) and `apple-touch-icon.png` (180, square, opaque);
- every `Icon-App-*.png` in the iOS `AppIcon.appiconset` (square, opaque).

Hand-written vector drawables (not generated; same geometry, all rows opaque white):

- `apps/mobile/android/app/src/main/res/drawable/ic_stat_velvet.xml`: the notification small icon (alpha-only silhouette, 24 dp, mark scaled 0.72 with a margin);
- `drawable/ic_launcher_monochrome.xml`: the Android 13 themed-icon layer, referenced by `<monochrome>` in `mipmap-anydpi-v26/ic_launcher.xml` (108 dp canvas, mark in the 66 dp safe zone).

Regenerate from the repo root:

```
uv run tool/icons/render_icons.py
```
