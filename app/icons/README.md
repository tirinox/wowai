# WowAI icons

A gold chat bubble on the app's dark warm ground (`#1c1911`, accent `#e2b545`).
Inside it, the pixel strip: the row of coloured cells the addon paints on screen to talk to the companion.
Four cells at 64 px and up, three snapped to whole pixels below that; the menu-bar glyph punches the cells out as holes.

| file | use |
|---|---|
| `icon.svg` | master, full-bleed square, 1024 |
| `icon-small.svg` | ≤ 48 px (32-unit grid, 3 cells) |
| `icon-mac.svg`, `icon-small-mac.svg` | same art on the macOS squircle tile; `tauri icon` does not mask, so `icon.icns` is built from these |
| `tray/tray.svg` | menu-bar template, pure black + alpha |
| `generated/` | point `bundle.icon` in `tauri.conf.json` here (32x32.png, 128x128.png, 128x128@2x.png, icon.icns, icon.ico) |
| `preview.png` | contact sheet: png/ico row, icns row, tray on light and dark bars |

## Regenerate

```sh
app/icons/regen.sh
```

It runs, in order:

```sh
rsvg-convert -w 1024 -h 1024 icon.svg -o icon-1024.png
npx -y @tauri-apps/cli@2 icon icon-1024.png -o generated   # then drops android/ ios/
rsvg-convert -w 32 -h 32 icon-small.svg -o generated/32x32.png
# icon.ico rewritten: 16/24/32/48 from icon-small.svg, 64/256 from icon.svg (inline node, PNG-in-ICO)
# icon.icns rewritten: iconset from icon-small-mac.svg (16, 16@2x, 32) and icon-mac.svg (rest), then
iconutil -c icns <dir>.iconset -o generated/icon.icns
rsvg-convert -w 22 -h 22 tray/tray.svg -o tray/trayTemplate.png
rsvg-convert -w 44 -h 44 tray/tray.svg -o tray/trayTemplate@2x.png
# preview.png: an SVG of data-URI <image>s rendered with rsvg-convert
```

Needs `rsvg-convert`, `iconutil` (macOS) and node/npx. No Blizzard assets; all art is original.
