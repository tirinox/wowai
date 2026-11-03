#!/bin/sh -e
# Regenerate every icon from the SVGs. Needs rsvg-convert, iconutil, node/npx.
cd "$(dirname "$0")"; T=$(mktemp -d); I=$T/i.iconset; mkdir $I
r() { rsvg-convert -w $2 -h $2 $1 -o $3; }
r icon.svg 1024 icon-1024.png
npx -y @tauri-apps/cli@2 icon icon-1024.png -o generated; rm -rf generated/android generated/ios
r icon-small.svg 32 generated/32x32.png
# icon.ico: tauri downsamples the 4-square art; swap in icon-small.svg for <=48 px
for s in 16 24 32 48; do r icon-small.svg $s $T/$s.png; done; for s in 64 256; do r icon.svg $s $T/$s.png; done
node -e 'const fs=require("fs"),[d,o]=process.argv.slice(1),S=[16,24,32,48,64,256],B=S.map(s=>fs.readFileSync(d+"/"+s+".png")),h=Buffer.alloc(6+16*S.length);let off=h.length;h.writeUInt16LE(1,2);h.writeUInt16LE(S.length,4);S.forEach((s,i)=>{const e=6+16*i;h[e]=h[e+1]=s&255;h.writeUInt16LE(1,e+4);h.writeUInt16LE(32,e+6);h.writeUInt32LE(B[i].length,e+8);h.writeUInt32LE(off,e+12);off+=B[i].length});fs.writeFileSync(o,Buffer.concat([h,...B]))' $T generated/icon.ico
# icon.icns: tauri does not mask, so build it from the squircle SVGs
r icon-small-mac.svg 16 $I/icon_16x16.png; r icon-small-mac.svg 32 $I/icon_16x16@2x.png; r icon-small-mac.svg 32 $I/icon_32x32.png; r icon-mac.svg 64 $I/icon_32x32@2x.png
for s in 128 256 512; do r icon-mac.svg $s $I/icon_${s}x$s.png; r icon-mac.svg $((s*2)) $I/icon_${s}x$s@2x.png; done
iconutil -c icns $I -o generated/icon.icns
r tray/tray.svg 22 tray/trayTemplate.png; r tray/tray.svg 44 tray/trayTemplate@2x.png
echo "path{fill:#fff}" > $T/w.css; rsvg-convert -s $T/w.css -w 44 -h 44 tray/tray.svg -o $T/tw.png
# preview.png: row 1 = png/ico art, row 2 = icns art, then tray on a light and a dark bar
img() { echo "<image x='$1' y='$2' width='$3' height='$3' href='data:image/png;base64,$(base64 -i $4)'/>"; }
x=24; b=""; for s in 16 32 64 128 256 512; do a=icon; [ $s -lt 64 ] && a=icon-small
  r $a.svg $s $T/w$s.png; r $a-mac.svg $s $T/m$s.png
  b="$b$(img $x $((536-s)) $s $T/w$s.png)$(img $x $((1072-s)) $s $T/m$s.png)<text x='$x' y='1112'>$s</text>"; x=$((x+s+32)); done
b="$b<rect x='$x' y='990' width='120' height='48' fill='#f4f1ea'/><rect x='$x' y='1040' width='120' height='48' fill='#2a2620'/>$(img $((x+48)) 1042 44 $T/tw.png)$(img $((x+12)) 1003 22 tray/trayTemplate.png)$(img $((x+48)) 992 44 tray/trayTemplate@2x.png)<text x='$x' y='1112'>tray 22, 44</text>"
echo "<svg xmlns='http://www.w3.org/2000/svg' width='$((x+144))' height='1130' font-family='Menlo' font-size='14' fill='#6e665a'><rect width='100%' height='100%' fill='#efebe3'/>$b</svg>" > $T/p.svg
rsvg-convert $T/p.svg -o preview.png; rm -rf $T
