// Answer overlay (src-tauri/src/overlay.rs positions the window, this draws and fades the text).
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const box = document.getElementById('box');
let timer;
window.__TAURI__.event.listen('wowai://overlay', ({ payload: p }) => {
  document.getElementById('q').innerHTML = `<b>WowAI</b> &gt; ${esc(p.question)}`;
  document.getElementById('a').innerHTML = p.error
    ? `<p class="err">${esc(p.error)}</p>`
    : p.lines.map((l) => `<p>${esc(l)}</p>`).join('');
  box.classList.add('on');
  // Reading time: 8 s + 60 ms per char, at most 45 s. The window stays up, click-through and empty.
  const chars = (p.error ?? p.lines.join(' ')).length;
  clearTimeout(timer);
  timer = setTimeout(() => box.classList.remove('on'), Math.min(8000 + 60 * chars, 45000));
});
