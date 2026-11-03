// WowAI UI: plain JS over window.__TAURI__ (withGlobalTauri), no bundler.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

let dict = {}, lang = 'ru', cfg = {}, presets = [], flavors = [], status = {}, perms = {}, history = [], lastError = '';

// ---- i18n
const t = (k, vars = {}) => (dict[k] ?? k).replace(/\{(\w+)\}/g, (_, v) => vars[v] ?? '');
async function setLang(l) {
  lang = l === 'en' ? 'en' : 'ru';
  dict = await (await fetch(`i18n/${lang}.json`)).json();
  document.documentElement.lang = lang;
  document.querySelectorAll('[data-i18n]').forEach((e) => (e.textContent = t(e.dataset.i18n)));
  document.querySelectorAll('[data-i18n-html]').forEach((e) => (e.innerHTML = t(e.dataset.i18nHtml)));
  document.querySelectorAll('[data-i18n-ph]').forEach((e) => (e.placeholder = t(e.dataset.i18nPh)));
  if (!$('pr-game').dataset.live) $('pr-game').value = t('prompt.game_example');
  renderPresets(); renderFlavors(); renderStatus(); renderHistory(); renderLimits(); renderSend();
}

// ---- tabs (from the mockup)
const tabs = [...document.querySelectorAll('.tab')];
tabs.forEach((tb) => tb.addEventListener('click', () => {
  tabs.forEach((o) => { o.setAttribute('aria-selected', o === tb); $(o.getAttribute('aria-controls')).hidden = o !== tb; });
  if (tb.id === 't-hist') loadHistory();
}));

// ---- config <-> form
const backendKind = () => document.querySelector('input[name=be]:checked').value;
// cfg is wowai_core::config::Config as JSON (flat) plus "api_key".
const cliField = (kind) => (kind === 'ClaudeCli' ? 'claude_path' : 'codex_path');
const cliName = (kind) => (kind === 'ClaudeCli' ? 'claude' : 'codex');
function fillForm() {
  const d = cfg.delivery ?? {};
  const r = document.querySelector(`input[name=be][value=${cfg.backend ?? 'Http'}]`); if (r) r.checked = true;
  $('url').value = cfg.base_url ?? ''; $('model').value = cfg.model ?? ''; $('cli').value = cfg[cliField(cfg.backend)] ?? '';
  $('key').value = cfg.api_key ?? '';
  $('pr-role').value = cfg.role ?? ''; $('pr-tone').value = cfg.tone ?? '';
  $('d-max').value = d.max_messages ?? 2; $('d-len').value = d.max_chars ?? 120;
  $('d-delay').value = d.delay_ms ?? 600; $('echo').checked = !!d.echo_question; $('d-key').value = d.key ?? 'SHIFT-F12'; $('d-mode').value = d.mode ?? 'Chat';
  toggleBackend();
}
function collect() {
  cfg.backend = backendKind();
  cfg.base_url = $('url').value.trim(); cfg.model = $('model').value.trim();
  cfg.preset = currentPreset()?.name ?? '';
  cfg.api_key = $('key').value;
  cfg.role = $('pr-role').value; cfg.tone = $('pr-tone').value;
  cfg.delivery = { ...cfg.delivery, mode: $('d-mode').value, max_messages: +$('d-max').value, max_chars: +$('d-len').value, delay_ms: +$('d-delay').value, echo_question: $('echo').checked, key: $('d-key').value.trim().toUpperCase() || 'SHIFT-F12' };
  cfg.lang = lang === 'en' ? 'En' : 'Ru';
  return cfg;
}
let saveTimer;
function save() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => invoke('save_config', { config: collect() }).catch((e) => showError(e)), 400);
  renderLimits(); renderStatusBar();
}
document.querySelectorAll('#p-ai input, #p-ai select, #p-prompt input, #p-prompt select, #p-prompt textarea')
  .forEach((e) => e.addEventListener('change', save));

// ---- game tab
async function loadFlavors() {
  const r = await invoke('get_flavors', { dir: cfg.install_dir ?? '' });
  $('wowpath').value = r.dir; flavors = r.flavors; renderFlavors(); renderStatusBar();
}
function renderFlavors() {
  const box = $('flavors');
  if (!flavors.length) { box.innerHTML = `<div class="item"><div class="hint">${esc(t('flavor.none'))}</div></div>`; return; }
  box.innerHTML = flavors.map((f, i) => {
    const [dot, label] = f.addon === 'installed' ? ['ok', t('flavor.installed', { v: f.addon_version })]
      : f.addon === 'unknown' ? ['warn', t('flavor.unknown')] : ['warn', t('flavor.not_installed')];
    const btns = f.addon === 'not_installed'
      ? `<button class="primary" data-act="install_addon" data-i="${i}">${esc(t('flavor.install'))}</button>`
      : `<button data-act="install_addon" data-i="${i}">${esc(t('flavor.reinstall'))}</button><button class="danger" data-act="uninstall_addon" data-i="${i}">${esc(t('flavor.remove'))}</button>`;
    const meta = [f.folder, f.client_version && `${t('flavor.client')} ${f.client_version}`, f.toc && `TOC ${f.toc}`].filter(Boolean).join(' · ');
    return `<div class="item"><div><div class="name">${esc(f.name)}</div><div class="meta">${esc(meta)}</div>
      <div><span class="dot ${dot}"></span>${esc(label)}</div></div><div class="row">${btns}</div></div>`;
  }).join('');
}
$('flavors').addEventListener('click', async (ev) => {
  const b = ev.target.closest('button[data-act]'); if (!b) return;
  b.disabled = true;
  try { await invoke(b.dataset.act, { flavorDir: flavors[b.dataset.i].dir }); lastError = ''; } catch (e) { showError(e); }
  await loadFlavors();
});
$('rescan').addEventListener('click', loadFlavors);
$('pick').addEventListener('click', async () => {
  const dir = await invoke('pick_install_dir'); if (!dir) return;
  cfg.install_dir = dir; save(); loadFlavors();
});
const renderSend = () => ($('send-hint').textContent = t($('send').checked ? 'send.hint_on' : 'send.hint_off'));
$('send').addEventListener('change', (e) => { invoke('set_send_enabled', { enabled: e.target.checked }); renderSend(); });

function setDot(id, cls) { $(id).className = `dot ${cls}`; }
function renderStatus() {
  const s = status;
  setDot('c-win-dot', s.window_found ? 'ok' : 'err');
  $('c-win').textContent = t(s.window_found ? 'conn.win_found' : 'conn.win_missing');
  $('c-win-meta').textContent = s.window ?? '';
  const fresh = s.heartbeat_age_ms != null && s.heartbeat_age_ms < 10000;
  setDot('c-frame-dot', fresh ? 'ok' : s.window_found ? 'warn' : 'err');
  $('c-frame').textContent = t(fresh ? 'conn.frame_ok' : 'conn.frame_missing');
  $('c-frame-meta').textContent = s.heartbeat_age_ms != null
    ? t('conn.heartbeat', { s: Math.round(s.heartbeat_age_ms / 1000), seq: s.last_seq ?? '-' }) : t('conn.no_frame');
  const mark = (v) => (v === 'granted' ? '✓' : v === 'denied' ? '✗' : '?');
  const allOk = perms.screen_recording === 'granted' && perms.accessibility === 'granted';
  setDot('c-perm-dot', allOk ? 'ok' : 'warn');
  $('c-perm-meta').textContent = `${t('conn.screen')} ${mark(perms.screen_recording)} · ${t('conn.ax')} ${mark(perms.accessibility)}`;
  renderStatusBar();
}
async function loadPerms() { perms = await invoke('get_macos_permissions'); renderStatus(); }

// ---- AI tab
function toggleBackend() {
  const http = backendKind() === 'Http';
  $('cli').value = cfg[cliField(backendKind())] ?? '';
  document.querySelectorAll('.http-only').forEach((e) => (e.hidden = !http));
  document.querySelectorAll('.cli-only').forEach((e) => (e.hidden = http));
}
document.querySelectorAll('input[name=be]').forEach((r) => r.addEventListener('change', toggleBackend));
$('cli').addEventListener('change', () => (cfg[cliField(backendKind())] = $('cli').value.trim() || null));
const currentPreset = () => presets.find((p) => p.base_url === $('url').value.trim());
function renderPresets() {
  const cur = currentPreset();
  $('preset').innerHTML = presets.map((p, i) => `<option value="${i}">${esc(p.name)}</option>`).join('')
    + `<option value="">${esc(t('ai.other'))}</option>`;
  $('preset').value = cur ? String(presets.indexOf(cur)) : '';
  renderLinks();
}
function renderLinks() {
  const p = currentPreset();
  for (const [id, url] of [['signup', p?.signup_url], ['getkey', p?.key_url]]) {
    $(id).dataset.url = url ?? '';
    $(id).style.visibility = url ? 'visible' : 'hidden';
  }
}
$('preset').addEventListener('change', () => {
  const p = presets[$('preset').value]; if (!p) return;
  $('url').value = p.base_url; renderLinks(); loadModels();
});
$('url').addEventListener('change', () => { renderPresets(); loadModels(); });
$('key').addEventListener('change', loadModels);
for (const id of ['signup', 'getkey']) $(id).addEventListener('click', (ev) => {
  ev.preventDefault(); if ($(id).dataset.url) window.__TAURI__.opener.openUrl($(id).dataset.url);
});
async function loadModels() {
  if (backendKind() !== 'Http') return;
  try {
    const models = await invoke('list_models', { baseUrl: $('url').value.trim(), apiKey: $('key').value });
    $('models').innerHTML = models.map((m) => `<option value="${esc(m)}">`).join('');
  } catch { $('models').innerHTML = ''; } // provider has no /models: free-text field
}
function pill(cls, text) { const p = $('test-result'); p.className = `pill ${cls}`; p.textContent = text; p.hidden = false; }
$('test').addEventListener('click', async () => {
  pill('', t('ai.testing'));
  try {
    const r = await invoke('test_provider', { config: collect() });
    pill('ok', `OK · ${r.model} · ${(r.latency_ms / 1000).toFixed(1)} ${t('unit.s')}`);
  } catch (e) { pill('err', String(e)); }
});
$('find').addEventListener('click', async () => {
  const name = cliName(backendKind());
  const p = await invoke('find_cli', { name });
  if (p) { $('cli').value = p; cfg[cliField(backendKind())] = p; save(); } else pill('err', `${name}: ${t('ai.not_found')}`);
});

// ---- prompt tab
function renderLimits() { $('pr-limits').value = t('prompt.limits_text', { n: $('d-max').value, c: $('d-len').value }); }
$('pr-reset').addEventListener('click', async () => {
  const p = await invoke('get_default_prompt', { lang });
  $('pr-role').value = p.role; $('pr-tone').value = p.tone; save();
});

// ---- history tab
async function loadHistory() {
  history = (await invoke('get_history')).sort((a, b) => tsOf(b) - tsOf(a));
  renderHistory(); renderStatusBar();
}
const tsOf = (e) => (typeof e.ts === 'number' ? (e.ts < 1e12 ? e.ts * 1000 : e.ts) : Date.parse(e.ts) || 0);
function renderHistory() {
  const q = $('search').value.trim().toLowerCase();
  $('hist').innerHTML = history
    .filter((e) => !q || `${e.question} ${e.answer}`.toLowerCase().includes(q))
    .map((e) => {
      const ch = String(e.channel ?? '').toLowerCase();
      const time = new Date(tsOf(e)).toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' });
      return `<tr><td class="t">${esc(time)}</td><td>${esc(e.character)}</td><td><span class="ch ${esc(ch)}">${esc(t('ch.' + ch))}</span></td>
        <td class="q">${esc(e.question)}</td><td class="a">${esc(e.answer)}</td><td class="t">${esc(e.model)}</td>
        <td class="t">${((e.latency_ms ?? 0) / 1000).toFixed(1)} ${esc(t('unit.s'))}</td></tr>`;
    }).join('');
}
$('search').addEventListener('input', renderHistory);
$('clear').addEventListener('click', async () => {
  const b = $('clear');
  if (!b.dataset.armed) { b.dataset.armed = 1; b.textContent = t('hist.confirm'); setTimeout(() => { delete b.dataset.armed; b.textContent = t('hist.clear'); }, 3000); return; }
  delete b.dataset.armed; b.textContent = t('hist.clear');
  await invoke('clear_history'); loadHistory();
});

// ---- status bar
function showError(e) { lastError = String(e); renderStatusBar(); }
function renderStatusBar() {
  setDot('st-dot', status.window_found ? 'ok' : 'err');
  $('st-wow').textContent = t(status.window_found ? 'st.wow_found' : 'st.wow_missing');
  const inst = flavors.find((f) => f.addon === 'installed');
  $('st-addon').textContent = inst ? t('st.addon', { v: inst.addon_version }) : t('st.no_addon');
  $('st-provider').textContent = (cfg.backend ?? 'Http') === 'Http'
    ? [currentPreset()?.name, cfg.model?.split('/').pop()].filter(Boolean).join(' · ')
    : t(cfg.backend === 'ClaudeCli' ? 'ai.be_claude' : 'ai.be_codex');
  const last = history.length ? Math.round((Date.now() - tsOf(history[0])) / 60000) : null;
  $('st-last').textContent = lastError ? t('st.error', { e: lastError }) : last == null ? t('st.never') : t('st.last', { m: last });
}
$('lang').addEventListener('click', (ev) => { ev.preventDefault(); setLang(lang === 'ru' ? 'en' : 'ru').then(save); });

// ---- events from the capture loop
listen('wowai://status', (e) => { status = e.payload; renderStatus(); });
listen('wowai://message', (e) => {
  const line = e.payload?.ctx?.game_line;
  if (line) { $('pr-game').value = line; $('pr-game').dataset.live = 1; }
});
listen('wowai://reply', (e) => { lastError = e.payload.error ?? ''; loadHistory(); });

// ---- boot
(async () => {
  invoke('set_send_enabled', { enabled: false }); // stage guard: a reloaded page always starts with sending off
  [cfg, presets, status] = await Promise.all([invoke('get_config'), invoke('get_presets'), invoke('get_status')]);
  // ponytail: core's Config always has lang (default Ru), so navigator.language only decides when it's absent
  await setLang(cfg.lang ? cfg.lang.toLowerCase() : navigator.language.startsWith('ru') ? 'ru' : 'en');
  fillForm(); renderPresets(); renderLimits();
  await Promise.all([loadFlavors(), loadPerms(), loadHistory()]);
  loadModels();
  setInterval(loadPerms, 5000);
})();
