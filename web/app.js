"use strict";
const $ = (s) => document.querySelector(s);
const dark = matchMedia("(prefers-color-scheme: dark)");
const themes = {
  light: { background: "#eff1f5", foreground: "#4c4f69", cursor: "#dc8a78", cursorAccent: "#eff1f5", selectionBackground: "#8839ef38", black: "#5c5f77", red: "#d20f39", green: "#40a02b", yellow: "#df8e1d", blue: "#1e66f5", magenta: "#ea76cb", cyan: "#179299", white: "#acb0be", brightBlack: "#6c6f85", brightRed: "#d20f39", brightGreen: "#40a02b", brightYellow: "#df8e1d", brightBlue: "#1e66f5", brightMagenta: "#ea76cb", brightCyan: "#179299", brightWhite: "#bcc0cc" },
  dark: { background: "#1e1e2e", foreground: "#cdd6f4", cursor: "#f5e0dc", cursorAccent: "#1e1e2e", selectionBackground: "#cba6f745", black: "#45475a", red: "#f38ba8", green: "#a6e3a1", yellow: "#f9e2af", blue: "#89b4fa", magenta: "#f5c2e7", cyan: "#94e2d5", white: "#bac2de", brightBlack: "#7f849c", brightRed: "#f38ba8", brightGreen: "#a6e3a1", brightYellow: "#f9e2af", brightBlue: "#89b4fa", brightMagenta: "#f5c2e7", brightCyan: "#94e2d5", brightWhite: "#a6adc8" },
};
let info = { sessions: [], accounts: {} }, open = "", ws = null, term = null, fit = null, retry = 0, retryTimer = 0;

// The key of this machine, from the link the page was opened by. It's kept here, which no other port of this address can see.
let key = localStorage.getItem("key") || "";
const signedOut = () => { localStorage.removeItem("key"); key = ""; $("#out").hidden = false; };
const ask = (path, body) => fetch(path, { headers: { "Content-Type": "application/json", Authorization: "Bearer " + key }, ...(body ? { method: "POST", body: JSON.stringify(body) } : {}) });
async function enter() {
  const [, how, what, name] = location.hash.match(/^#(key|ticket)=([0-9a-f]+)(?:&open=(.+))?$/) || [];
  if (how) {
    history.replaceState(null, "", name ? "/#" + name : "/");
    const k = how === "key" ? what : (await (await ask("/api/redeem", { ticket: what })).json().catch(() => ({}))).key;
    if (k) { key = k; localStorage.setItem("key", k); }
  }
  $("#out").hidden = !!key;
  return !!key;
}
const api = async (path, body) => {
  if (!key) throw new Error("signed out");
  const r = await ask("/api/" + path, body);
  if (r.status === 403) { signedOut(); throw new Error("signed out"); }
  const a = await r.json();
  if (a.error) throw new Error(a.error);
  return a;
};
const el = (t, text, cls) => { const e = document.createElement(t); if (text != null) e.textContent = text; if (cls) e.className = cls; return e; };
const short = (p) => (info.home && p.startsWith(info.home) ? "~" + p.slice(info.home.length) : p);
const gb = (b) => (b >= 1e9 ? (b / 2 ** 30).toFixed(1) + " GB" : Math.round(b / 2 ** 20) + " MB");
const count = (n) => (n < 1000 ? String(n) : n < 999500 ? Math.round(n / 1000) + "k" : (n / 1e6).toFixed(1) + "M");
const full = (s) => (s.window && s.context ? Math.min(100, Math.floor((s.context * 100) / s.window)) : null);
const context = (s) => (full(s) != null ? full(s) + "%" : s.context ? count(s.context) : "");
// claude-opus-5-6 as opus 5.6; others by the name they have.
const model = (m) => (m?.startsWith("claude-") ? m.slice(7).replace(/-\d{8}$/, "").replace(/((?:-\d+)+)$/, (v) => " " + v.slice(1).replaceAll("-", ".")) : m || "");
const since = (ms) => { const m = Math.floor((Date.now() - ms) / 60000); return m < 1 ? "" : m < 60 ? " " + m + " min" : " " + Math.floor(m / 60) + " h"; };
// What an agent is at; or, when its last answer was that its key is no good, that.
const at = (s) => ({ busy: "working", waiting: "needs you" }[s.turn] || (s.state === "running" && s.trouble) || "");
const up = (ms) => { const s = Math.max(0, Math.floor((Date.now() - ms) / 1000)); return s < 60 ? s + " s" : s < 3600 ? Math.floor(s / 60) + " min" : s < 86400 ? Math.floor(s / 3600) + " h" : Math.floor(s / 86400) + " d"; };
const day = (t) => { const d = Math.floor((Date.now() / 1000 - t) / 86400); return d < 1 ? "today" : d < 2 ? "yesterday" : d < 60 ? d + " days ago" : new Date(t * 1000).toLocaleDateString(); };
const kinds = { claude: "Claude Code", codex: "Codex", kimi: "Kimi", shell: "Shell", command: "Command" };
const say = (t) => { $("#say").hidden = !t; $("#say").textContent = t || ""; };

// What a session is, at a glance: the agent in it, or a terminal.
const ray = (n, a, b) => Array.from({ length: n }, (_, i) => { const t = (i * 2 * Math.PI) / n, p = (q) => (12 + q * Math.cos(t)).toFixed(1) + " " + (12 + q * Math.sin(t)).toFixed(1); return "M" + p(a) + "L" + p(b); }).join("");
const marks = { claude: ray(10, 2.5, 9.5), codex: "M12 3l7.8 4.5v9L12 21l-7.8-4.5v-9zM12 8.5l3 1.75v3.5L12 15.5l-3-1.75v-3.5z", kimi: "M19 14.5A8 8 0 1 1 9.5 5a6.5 6.5 0 0 0 9.5 9.5z", shell: "M5 7l5 5-5 5M12.5 17H19" };
const whatIs = (s) => (s.runs && s.state !== "ended" && s.state !== "lost" ? s.runs : s.kind);
function mark(what) {
  const k = marks[what] ? what : "shell", e = el("span", null, "mark " + k), v = document.createElementNS("http://www.w3.org/2000/svg", "svg"), d = document.createElementNS(v.namespaceURI, "path");
  for (const [a, b] of Object.entries({ viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", "stroke-width": "2", "stroke-linecap": "round", "stroke-linejoin": "round", "aria-hidden": "true" })) v.setAttribute(a, b);
  d.setAttribute("d", marks[k]);
  v.append(d); e.append(v);
  return e;
}

function list() {
  $("#host").textContent = info.host || "afk";
  const box = $("#list"), had = document.activeElement?.dataset?.name;
  const names = new Set(info.sessions.map((s) => s.id)), rows = [];
  const put = (of, d) => { for (const s of info.sessions) if ((names.has(s.parent) && s.parent !== s.id ? s.parent : null) === of && d < 10) { rows.push([s, d]); put(s.id, d + 1); } };
  put(null, 0);
  box.replaceChildren(...rows.map(([s, d]) => {
    const b = el("button");
    b.dataset.name = s.id;
    if (d) { b.style.marginLeft = d + "rem"; b.style.width = `calc(100% - ${d}rem)`; b.title = "Started by " + (info.sessions.find((p) => p.id === s.parent)?.name ?? ""); }
    b.setAttribute("aria-current", String(s.id === open));
    const crash = s.state === "ended" && s.code !== 0;
    const over = s.state === "ended" || s.state === "lost", does = over ? "ended" : s.state === "running" ? at(s) + (s.turn === "busy" && s.turn_at ? since(s.turn_at) : "") : s.state;
    b.classList.toggle("off", over);
    const what = whatIs(s);
    b.append(mark(what), el("b", s.name), el("span", does || (s.memory ? gb(s.memory) : ""), "st " + (crash || (!over && s.trouble && at(s) === s.trouble) ? "crash" : s.state === "running" ? s.turn : s.state)), el("small", over ? s.why : [model(s.model) || kinds[what] || what, context(s), s.account, short(s.cwds?.[0] || s.cwd)].filter(Boolean).join(" · ")));
    b.onclick = () => show(s.id);
    return b;
  }));
  if (!info.sessions.length) box.append(el("div", "No sessions here yet.", "none"));
  if (had) box.querySelector(`[data-name="${CSS.escape(had)}"]`)?.focus();
}
function bar(s) {
  $("#bar").hidden = !open;
  if (!s) return;
  $("#name").textContent = s.name;
  document.title = s.name + " · afk";
  const over = s.state === "ended";
  $("#info").textContent = [s.state === "shell" ? "a shell in its place" : over ? s.why : s.title || kinds[s.kind] || s.kind, short(s.cwd || "")].filter(Boolean).join(" · ");
  $("#acct").hidden = s.kind !== "claude" && s.kind !== "codex";
  $("#acct").textContent = s.account || "default";
  const now = info.sessions.find((x) => x.id === s.id) || s, f = full(now);
  $("#full").hidden = !now.context || over;
  $("#full").textContent = [model(now.model), context(now)].filter(Boolean).join(" · ") + " ·";
  $("#full").title = `${count(now.context || 0)} tokens in its context${now.window ? " of " + count(now.window) : ""}${now.effort ? ", " + now.effort + " effort" : ""}`;
  $("#full").className = f >= 85 ? "st crash" : f >= 70 ? "st waiting" : "st";
  $("#resume").hidden = $("#shell").hidden = !over;
  $("#procs").hidden = over || s.state === "lost";
  $("#resume").textContent = s.kind === "claude" || s.kind === "codex" ? "Resume" : "Start again";
}
async function load() {
  try { info = await api("ls"); } catch (e) { return; }
  list();
  if (open) { const s = info.sessions.find((x) => x.id === open); if (s) bar(s); }
}

function terminal() {
  if (term) return;
  term = new Terminal({ allowProposedApi: true, fontFamily: 'ui-monospace, "SF Mono", Menlo, "Cascadia Mono", "DejaVu Sans Mono", "JetBrainsMono Nerd Font Mono", "JetBrainsMono Nerd Font", "Symbols Nerd Font Mono", monospace', fontSize: innerWidth < 700 ? 12 : 13, scrollback: 5000, theme: themes[dark.matches ? "dark" : "light"], macOptionIsMeta: true, minimumContrastRatio: 4.5, vtExtensions: { kittyKeyboard: true } });
  // How many columns a character takes, as afk and the programs in it count: an emoji takes two. xterm's own count is from
  // before most of them, its addon's from before the newest.
  new Unicode11Addon.Unicode11Addon().activate({ unicode: { register(p) {
    const w = p.wcwidth.bind(p);
    p.wcwidth = (c) => ((c >= 0x1f90c && c <= 0x1f9ff) || (c >= 0x1fa70 && c <= 0x1faff) || (c >= 0x1f6d5 && c <= 0x1f6df) ? 2 : w(c));
    term.unicode.register(p); term.unicode.activeVersion = p.version;
  } } });
  fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.open($("#term"));
  try { const g = new WebglAddon.WebglAddon(); g.onContextLoss(() => g.dispose()); term.loadAddon(g); } catch {}
  const enc = new TextEncoder();
  const send = (b) => { if (ws?.readyState === 1) ws.send(b); };
  term.onData((d) => send(enc.encode(d)));
  term.onBinary((d) => send(Uint8Array.from(d, (c) => c.charCodeAt(0))));
  // The session's own screen answers what programs ask; an answer from here too would be typed into them.
  for (const id of [{ final: "c" }, { prefix: ">", final: "c" }, { prefix: "=", final: "c" }, { final: "n" }, { prefix: "?", final: "n" }, { prefix: "?", final: "u" }]) term.parser.registerCsiHandler(id, () => true);
  let t = 0;
  new ResizeObserver(() => { clearTimeout(t); t = setTimeout(size, 60); }).observe($("#term"));
}
let mine = "";
function size() {
  if (!open || $("#term").hidden) return;
  const p = fit.proposeDimensions();
  if (!p?.cols || !p.rows) return;
  mine = p.cols + " " + p.rows;
  if (ws?.readyState === 1) ws.send(mine);
}

function show(name) {
  open = name;
  history.replaceState(null, "", "#" + name);
  document.body.classList.add("open");
  $("#empty").hidden = true;
  $("#term").hidden = false;
  terminal();
  retry = 0;
  bar(info.sessions.find((s) => s.id === name) || { name: "", kind: "", state: "" });
  list();
  join();
}
function join() {
  clearTimeout(retryTimer);
  if (ws) { ws.onclose = ws.onmessage = null; ws.close(); }
  const name = open, p = fit.proposeDimensions() || { cols: 100, rows: 30 };
  const w = (ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws/${name}?cols=${p.cols}&rows=${p.rows}`, ["afk", key]));
  w.binaryType = "arraybuffer";
  w.onopen = () => { retry = 0; say(""); term.focus(); };
  w.onmessage = (m) => {
    if (typeof m.data !== "string") return term.write(new Uint8Array(m.data));
    const s = JSON.parse(m.data);
    if (s.state === "removed") { close(); return load(); }
    // The terminal takes the session's size, which is that of whoever typed last.
    if (term.cols !== s.cols || term.rows !== s.rows) term.resize(s.cols, s.rows);
    bar(s);
    const i = info.sessions.findIndex((x) => x.id === s.id);
    if (i >= 0) { info.sessions[i] = { ...info.sessions[i], ...s, memory: info.sessions[i].memory }; list(); } else load();
  };
  w.onclose = async () => {
    if (open !== name) return;
    await load();
    if (open !== name) return;
    if (info.sessions.length && !info.sessions.some((s) => s.id === name)) return close();
    say("Connection lost. Trying again…");
    retryTimer = setTimeout(join, Math.min(5000, 300 * 2 ** retry++));
  };
}
function close() {
  open = "";
  clearTimeout(retryTimer);
  if (ws) { ws.onclose = null; ws.close(); ws = null; }
  term?.reset();
  say("");
  history.replaceState(null, "", "/");
  document.title = "afk";
  document.body.classList.remove("open");
  $("#term").hidden = $("#bar").hidden = true;
  $("#empty").hidden = false;
  list();
}

const form = $("#new form"), f = form.elements;
function kindSet() {
  const k = f.kind.value;
  for (const l of form.querySelectorAll("[data-for]")) l.hidden = !l.dataset.for.split(" ").includes(k);
  // Who it is and how much is used, once that's known.
  const says = (n, t) => { const a = accts.find((x) => x.kind === k && x.name === n); return [t, a?.known && !a.signed_in ? "not signed in" : a?.email, a?.usage.length ? most(a) + "% used" : ""].filter(Boolean).join(" · "); }, had = f.account.value;
  f.account.replaceChildren(new Option(says("default", "This machine's login"), ""), ...(info.accounts[k] || []).map((a) => new Option(says(a, a), a)));
  if ([...f.account.options].some((o) => o.value === had)) f.account.value = had;
}
$("#add").onclick = $("#add2").onclick = () => { form.querySelector(".err").hidden = true; f.name.value = f.prompt.value = ""; f.worktree.checked = false; $("#mem").hidden = !info.linux; f.account.value = ""; kindSet(); $("#new").showModal(); api("accounts").then((r) => { accts = r.accounts; if ($("#new").open) kindSet(); }, () => {}); };
$("#cancel").onclick = () => $("#new").close();
f.kind.onchange = kindSet;
form.onsubmit = async (e) => {
  e.preventDefault();
  const go = $("#go"), k = f.kind.value, err = form.querySelector(".err");
  go.disabled = true;
  err.hidden = true;
  try {
    const r = await api("new", { kind: k, name: f.name.value, cwd: f.cwd.value, account: k === "claude" || k === "codex" ? f.account.value : "", model: k === "shell" ? "" : f.model.value, memory: info.linux ? f.memory.value : "", yolo: k !== "shell" && f.yolo.checked, worktree: f.worktree.checked, prompt: k === "shell" ? "" : f.prompt.value });
    $("#new").close();
    await load();
    show(r.id);
  } catch (x) { err.textContent = x.message; err.hidden = false; }
  go.disabled = false;
};
const holds = (t) => [t.gone && "its folder is gone", t.changed && `${t.changed} file${t.changed === 1 ? "" : "s"} not committed`, t.ignored?.length && `ignored files: ${t.ignored.slice(0, 4).join(", ")}`, t.unpushed && `${t.unpushed} commit${t.unpushed === 1 ? "" : "s"} nowhere else`, t.locked && "locked"].filter(Boolean).join(", ");
$("#rm").onclick = async () => {
  const name = open, s = info.sessions.find((x) => x.id === name);
  const own = (await api("of", { name }).catch(() => ({ worktrees: [] }))).worktrees, free = own.filter((t) => t.safe);
  const go = () => api("rm", { name, worktrees: !!$("#owns input")?.checked }).then((r) => { if (r.said?.length) say(r.said.join(" ")); return load(); }, (e) => say(e.message));
  $("#owns").replaceChildren(...own.filter((t) => !t.safe).map((t) => el("p", `Its worktree ${short(t.path)} stays: ${holds(t) || "git couldn't read it"}.`)));
  if (free.length) { const l = el("label", null, "check"), c = el("input"); c.type = "checkbox"; c.checked = true; l.style.paddingLeft = "0"; l.append(c, ` Also remove ${free.length === 1 ? "its worktree " + short(free[0].path) : `its ${free.length} worktrees`} (nothing in ${free.length === 1 ? "it" : "them"} would be lost)`); $("#owns").append(l); }
  if (s && !own.length && (s.state === "ended" || s.state === "lost")) return go();
  $("#sure h2").textContent = "Remove " + (s?.name ?? "it") + "?";
  $("#sure").onclose = () => { if ($("#sure").returnValue === "yes") go(); else term.focus(); };
  $("#sure").returnValue = "";
  $("#sure").showModal();
};
for (const op of ["resume", "shell"]) $("#" + op).onclick = () => { api(op, { name: open }).catch((e) => say(e.message)); term.focus(); };
// The accounts agents here can run on: how much of each is used, who's on it, moving one, another one.
let accts = [];
const left = (t) => { const m = Math.max(0, Math.round((t * 1000 - Date.now()) / 60000)); return m < 60 ? m + " min" : m < 2880 ? Math.floor(m / 60) + " h" : Math.round(m / 1440) + " d"; };
const acErr = (t) => { const e = $("#ac .err"); e.hidden = !t; e.textContent = t || ""; };
// "claude key" and "codex key" are for an account that runs on an API key.
async function signIn(kind, account) {
  const [k, key] = kind.split(" ");
  if (key) return putKey(k, account);
  signing(k, account);
}
// Signing in: the link to open, the code to take there or bring back, and how it went.
const si = $("#si"), sq = (q) => si.querySelector(q);
let sign = null, signTurn = 0;
const near = ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);
function signShow() {
  const i = sign, on = i.state === "open" || i.state === "checking";
  sq("h2").textContent = (i.state === "done" ? "Signed in" : "Sign in") + " · " + (i.kind === "claude" ? "Claude" : "Codex") + (i.account ? " · " + i.account : "");
  sq(".wait").hidden = i.state !== "starting" && i.state !== "checking";
  sq(".wait").textContent = i.state === "checking" ? "Signing in…" : "Getting the link…";
  sq(".go").hidden = i.state !== "open";
  if (i.link) sq("a").href = i.link;
  sq(".shown").hidden = !i.code;
  sq("output").textContent = i.code;
  sq(".asked").hidden = !i.asks;
  sq(".done").hidden = i.state !== "done";
  sq(".done").textContent = "It's signed in" + (i.email ? " as " + i.email : "") + (i.plan ? " (" + i.plan + ")" : "") + "." + (i.same ? " That's the same account as " + i.same + ", so nothing is gained by having both. To use another one, sign out of it in your browser first and sign in again." : "");
  sq(".err").hidden = !i.said;
  sq(".err").textContent = i.said;
  sq(".term").hidden = !i.id || !(on || i.state === "starting");
  sq(".again").hidden = i.state !== "failed";
  sq(".agent").hidden = i.state !== "done";
  sq(".x").textContent = i.state === "done" ? "Done" : i.state === "failed" ? "Close" : "Cancel";
}
async function signing(kind, account) {
  const turn = ++signTurn, fails = (e) => { if (turn === signTurn) { sign = { ...sign, state: "failed", said: e.message }; signShow(); } };
  sign = { kind, account, state: "starting", link: "", code: "", said: "", id: "", again: account };
  sq("#sicode").value = "";
  signShow();
  if (!si.open) si.showModal();
  try {
    const r = await api("sign-in", { kind, account, far: !near });
    // Called off meanwhile.
    if (turn !== signTurn) return void api("sign-in", { id: r.id, cancel: true }).catch(() => {});
    sign = { ...sign, ...r }; signShow();
    if (sign.asks && matchMedia("(pointer: fine)").matches) sq("a").focus();
    while (sign.state !== "done" && sign.state !== "failed") {
      await new Promise((d) => setTimeout(d, 1500));
      if (turn !== signTurn) return;
      const n = await api("sign-in", { id: sign.id }).catch((e) => { if (e.message === "signed out") throw e; return null; });
      if (turn !== signTurn) return;
      // One that's gone says no more whose it was.
      if (n) { sign = { ...sign, ...n, kind: n.kind || sign.kind, account: n.account || sign.account }; signShow(); }
    }
    await load();
    look().catch(() => {});
  } catch (e) { fails(e); }
}
function signEnd() { signTurn++; if (sign?.id && !["done", "failed"].includes(sign.state)) api("sign-in", { id: sign.id, cancel: true }).then(() => load().then(look), () => {}); sign = null; if (si.open) si.close(); }
sq("form").onsubmit = async (e) => {
  e.preventDefault();
  const c = sq("#sicode"), turn = signTurn;
  if (!sign?.asks || !c.value.trim()) return c.focus();
  sign = { ...sign, state: "checking", said: "" }; signShow();
  try { const r = await api("sign-in", { id: sign.id, code: c.value }); if (turn === signTurn && r.state !== "open") sign = { ...sign, ...r, kind: r.kind || sign.kind, account: r.account || sign.account }; }
  catch (x) { if (turn === signTurn) sign = { ...sign, state: "open", said: x.message }; }
  if (turn === signTurn) signShow();
};
const copied = (b, t) => navigator.clipboard?.writeText(t).then(() => { const w = b.textContent; b.textContent = "Copied"; setTimeout(() => { b.textContent = w; }, 1200); }, () => {});
sq(".link").onclick = (e) => copied(e.target, sign.link);
sq(".copy").onclick = (e) => copied(e.target, sign.code);
sq(".x").onclick = signEnd;
si.oncancel = (e) => { e.preventDefault(); signEnd(); };
sq(".again").onclick = () => signing(sign.kind, sign.again);
sq(".term").onclick = async () => { const id = sign.id; sign = null; signTurn++; si.close(); $("#ac").close(); await load(); show(id); };
sq(".agent").onclick = () => { const { kind, account } = sign; signEnd(); agentOn(kind, account); };
// Putting in a key: a new account's, or another one for an account that has one. afk tries it before anything is changed.
const ky = $("#ky"), kq = (q) => ky.querySelector(q), maker = (k) => (k === "claude" ? "Anthropic" : "OpenAI");
let putting = null;
function keyShow() {
  const p = putting, i = kq("#kykey");
  kq("h2").textContent = (p.kind === "claude" ? "Claude" : "Codex") + " API key" + (p.account ? " · " + p.account : "");
  kq(".how").textContent = p.old ? "It takes the place of the key ending in " + p.old + ", once " + maker(p.kind) + " accepts it." : "afk asks " + maker(p.kind) + " whether it works, and keeps it on " + (info.host || "this machine") + ", readable only by you.";
  kq(".how").hidden = i.hidden = kq("label").hidden = kq(".go").hidden = !!p.done;
  i.disabled = kq(".go").disabled = !!p.busy;
  kq(".go").textContent = p.busy ? "Testing…" : "Test and save";
  kq(".done").textContent = p.done || ""; kq(".done").hidden = !p.done;
  kq(".err").textContent = p.err || ""; kq(".err").hidden = !p.err;
  kq(".agent").hidden = !p.done; kq(".x").textContent = p.done ? "Done" : "Cancel";
}
function putKey(kind, account, old) { putting = { kind, account, old }; kq("#kykey").value = ""; keyShow(); ky.showModal(); kq("#kykey").focus(); }
kq("form").onsubmit = async (e) => {
  e.preventDefault();
  const p = putting, i = kq("#kykey");
  if (p.busy || p.done) return;
  if (!i.value.trim()) return i.focus();
  p.busy = true; p.err = ""; keyShow();
  try { const r = await api("key", { kind: p.kind, account: p.account, key: i.value.trim(), again: !!p.old }); i.value = ""; p.account = r.account; p.done = "The key ending in " + r.ends + " is saved. " + r.said; } catch (x) { p.err = x.message; }
  p.busy = false;
  if (p.done) load().then(look).catch(() => {});
  if (putting === p) { keyShow(); if (p.err) i.focus(); }
};
ky.onclose = () => { putting = null; kq("#kykey").value = ""; };
kq(".x").onclick = () => ky.close();
kq(".agent").onclick = () => { const { kind, account } = putting; ky.close(); agentOn(kind, account); };
function agentOn(kind, account) { $("#ac").close(); $("#add").onclick(); f.kind.value = kind; kindSet(); f.account.value = account === "default" ? "" : account; }
async function moveTo(s, to, force) {
  acErr("");
  try { await api("move", { name: s.id, account: to, force }); } catch (e) { acErr(e.message); }
  await load();
  accounts();
}
async function moveAll(kind, from, to) {
  acErr("");
  try { const bad = (await api("move", { kind, from, account: to })).went.filter((w) => w.error); if (bad.length) acErr(bad.map((w) => w.name + ": " + w.error).join("\n")); } catch (e) { acErr(e.message); }
  await load();
  accounts();
}
const most = (a) => Math.max(...a.usage.map((w) => w.percent));
// Where to: the one with the most left first.
function mover(label, says, to, go) {
  const m = el("select"), l = [...to].sort((x, y) => (x.usage.length ? most(x) : 101) - (y.usage.length ? most(y) : 101));
  m.setAttribute("aria-label", label);
  m.append(new Option(says, ""), ...l.map((x) => new Option(x.name + (x.usage.length ? " (" + most(x) + "% used)" : ""), x.name)));
  m.onchange = () => { m.disabled = true; go(m.value); };
  return m;
}
function accounts() {
  $("#ac .cards").replaceChildren(...accts.map((a) => {
    const c = el("article", null, "card"), h = el("header"), who = el("div"), on = info.sessions.filter((s) => s.kind === a.kind && (s.account || "default") === a.name);
    who.append(el("b", (a.kind === "claude" ? "Claude" : "Codex") + " · " + a.name), el("small", !a.known ? "Looking…" : a.key ? "API key ending in " + a.key.ends + (a.key.added ? " · put in " + day(a.key.added) : "") : a.signed_in ? [a.email, a.plan].filter(Boolean).join(" · ") || "signed in" : "not signed in"));
    const go = el("button", "New agent", null), si = el("button", a.key ? "Change the key" : a.known && !a.signed_in ? "Sign in" : "Sign in again", (a.known && !a.signed_in) || a.key?.state === "refused" ? "main" : "plain");
    go.onclick = () => { $("#ac").close(); $("#add").onclick(); f.kind.value = a.kind; f.account.value = ""; kindSet(); f.account.value = a.name === "default" ? "" : a.name; };
    si.onclick = () => a.key ? putKey(a.kind, a.name, a.key.ends) : signIn(a.kind, a.name).catch((e) => acErr(e.message));
    h.append(mark(a.kind), who, si, go);
    if (a.name !== "default" && !on.length) { const x = el("button", "Remove", "bad plain"); x.onclick = () => { if (confirm((a.key ? "Remove the account " + a.name + " and its key" : "Sign out and remove the account " + a.name) + " from this machine? Conversations stay.")) api("account-rm", { kind: a.kind, account: a.name }).then(look, (e) => acErr(e.message)); }; h.insertBefore(x, si); }
    c.append(h);
    if (a.usage.length) { const u = el("div", null, "use"); u.append(...a.usage.map((w) => { const d = el("div", w.what, w.percent >= 95 ? "full" : w.percent >= 80 ? "hi" : ""), i = el("i"); d.append(el("span", w.percent + "%" + (w.resets ? " · " + left(w.resets) + " left" : "")), i); i.style.setProperty("--p", w.percent + "%"); return d; })); c.append(u); }
    else if (a.note) c.append(el("small", a.note[0].toUpperCase() + a.note.slice(1) + ".", ["refused", "credit"].includes(a.key?.state) ? "no" : ""));
    if (on.length) {
      const o = el("div", null, "on"), to = accts.filter((x) => x.kind === a.kind && x.name !== a.name && x.signed_in && x.key?.state !== "refused");
      o.append(...on.map((s) => {
        const d = el("div"), open = el("button", "Open", "plain");
        open.onclick = () => { $("#ac").close(); show(s.id); };
        d.append(el("b", s.name), el("span", at(s) || (s.state === "running" ? "idle" : s.state), "st " + (s.trouble && at(s) === s.trouble ? "crash" : s.turn)), open);
        if (s.to) { const w = el("small", s.to === a.name ? "restarts with the new key when it's done" : "moves to " + s.to + " when it's done"), n = el("button", "Now", "plain"), x = el("button", "Stay", "plain"); n.hidden = s.to === a.name; n.onclick = () => { if (confirm("Stop what " + s.name + " is doing, and move it now?")) moveTo(s, s.to, true); }; x.onclick = () => moveTo(s, a.name); d.append(w, n, x); return d; }
        if (to.length) d.append(mover("Move " + s.name + " to another account", "Move to…", to, (v) => moveTo(s, v)));
        return d;
      }));
      if (to.length && on.filter((s) => s.state === "running").length > 1) { const d = el("div", null, "all"); d.append(mover("Move everyone on " + a.name + " to another account", "Move everyone to…", to, (v) => moveAll(a.kind, a.name, v))); o.append(d); }
      c.append(o);
    }
    return c;
  }));
}
async function look() {
  acErr("");
  if (!accts.length) $("#ac .cards").replaceChildren(el("p", "Looking…", "none"));
  accts = (await api("accounts")).accounts;
  accounts();
}
$("#accts").onclick = $("#acct").onclick = () => { $("#ac").showModal(); accounts(); look().catch((e) => acErr(e.message)); };
$("#acx").onclick = () => $("#ac").close();
$("#acnew").onsubmit = (e) => { e.preventDefault(); const n = e.target.elements; signIn(n.kind.value, n.account.value).then(() => { n.account.value = ""; }, (x) => acErr(x.message)); };

// What runs in the session, asked again while it's looked at; stopping one, or killing it.
let looking = 0;
const psSay = (t, bad) => { const e = $("#ps .err"); e.hidden = !t; e.textContent = t || ""; e.style.color = bad ? "" : "var(--soft)"; };
function procs(of, l) {
  const box = $("#ps ul"), had = document.activeElement?.dataset?.end, head = el("li", null, "head"), s = info.sessions.find((x) => x.id === of);
  head.append(el("div", "Command"), ...["CPU", "Memory", "Up"].map((t) => el("span", t, "n")), el("span"));
  box.replaceChildren(...(l.length ? [head] : []), ...l.map((p) => {
    const li = el("li"), what = el("div"), c = el("code", p.short || p.command || "?"), sm = el("small", p.pid + (p.main ? " · the session's own program" : "")), act = el("span", null, "do");
    li.style.setProperty("--d", Math.min(p.depth, innerWidth < 700 ? 4 : 10));
    c.title = p.command;
    if (p.ports.length) sm.append(" · ", el("b", p.ports.map((n) => ":" + n).join(" ")));
    if (p.cwd && p.cwd !== (s?.cwds?.[0] || s?.cwd)) sm.append(" · " + short(p.cwd));
    what.append(c, sm);
    const under = p.under ? (p.under === 1 ? " and the one under it" : " and the " + p.under + " under it") : "";
    for (const force of p.main ? [] : info.asks === false ? [true] : [false, true]) {
      const b = el("button", force ? "Kill" : "Stop", force ? "bad" : "");
      b.dataset.end = p.pid + (force ? "k" : "s");
      b.title = (force ? "End it at once" : "Ask it to end") + (under ? "," + under : "");
      b.onclick = async () => {
        if ((force || under) && !confirm((force ? "Kill " : "Stop ") + (p.short || p.pid).slice(0, 80) + under + "?" + (force ? " What it hasn't saved is lost." : ""))) return;
        for (const x of act.children) x.disabled = true;
        psSay((force ? "Killing " : "Stopping ") + (p.short || p.pid).slice(0, 80) + "…");
        try { const r = await api("kill", { name: of, pid: p.pid, started: p.started, force }); psSay(r.said + "." + (r.gone ? "" : " Kill ends it at once."), !r.gone); } catch (e) { psSay(e.message, true); }
        lookProcs(of);
      };
      act.append(b);
    }
    li.append(what, el("span", Math.round(p.cpu) + "%", "n" + (p.cpu >= 50 ? " hot" : "")), el("span", gb(p.memory), "n"), el("span", up(p.started), "n"), act);
    return li;
  }));
  if (!l.length) box.append(el("li", "Nothing runs in it.", "none"));
  if (had) box.querySelector(`[data-end="${had}"]`)?.focus();
}
async function lookProcs(of) {
  const turn = ++looking;
  while (turn === looking && $("#ps").open) {
    try { const l = (await api("ps", { name: of })).processes; if (turn !== looking) return; procs(of, l); } catch (e) { if (turn !== looking) return; if (!$("#ps li:not(.none)")) $("#ps ul").replaceChildren(); psSay(e.message, true); }
    await new Promise((d) => setTimeout(d, document.hidden ? 5000 : 2000));
  }
}
$("#procs").onclick = () => { psSay(""); $("#ps h2").textContent = "Running in " + (info.sessions.find((x) => x.id === open)?.name ?? ""); $("#ps ul").replaceChildren(el("li", "Looking…", "none")); $("#ps").showModal(); lookProcs(open); };
$("#psx").onclick = () => $("#ps").close();
$("#ps").onclose = () => { looking++; term?.focus(); };

async function trees() {
  const box = $("#wt ul"), err = $("#wt .err");
  if (!box.children.length) box.replaceChildren(el("li", "Looking…"));
  const l = (await api("wt?size=1")).worktrees;
  box.replaceChildren(...l.map((t) => {
    const li = el("li"), has = holds(t), b = el("button", "Remove");
    const who = t.session ? t.session + (t.here ? "" : " (gone)") : "nobody on record";
    const sm = el("small", [t.branch || "no branch", who, t.size ? gb(t.size) : ""].filter(Boolean).join(" · ") + " · ");
    sm.append(el("span", has || (t.safe ? "nothing of its own" : "couldn't be read"), t.safe ? "" : "has"));
    const nm = el("b", short(t.path)); nm.title = t.path;
    li.append(nm, sm);
    if (t.safe) { li.append(b); b.onclick = async () => { b.disabled = true; err.hidden = true; try { await api("wt-rm", { path: t.path }); li.remove(); } catch (e) { err.textContent = e.message; err.hidden = false; b.disabled = false; } }; }
    return li;
  }));
  if (!l.length) box.append(el("li", "No worktrees on record here."));
}
$("#trees").onclick = () => { $("#wt .err").hidden = true; $("#wt ul").replaceChildren(); $("#wt").showModal(); trees().catch((e) => { $("#wt .err").textContent = e.message; $("#wt .err").hidden = false; }); };
$("#wtx").onclick = () => $("#wt").close();
$("#back").onclick = close;
dark.onchange = () => { if (term) term.options.theme = themes[dark.matches ? "dark" : "light"]; };
setInterval(() => { if (!document.hidden) load(); }, 3000);
document.addEventListener("visibilitychange", () => { if (!document.hidden) load(); });
addEventListener("hashchange", () => { if (/^#(key|ticket)=/.test(location.hash)) location.reload(); });
enter().then(load).then(() => { const n = decodeURIComponent(location.hash.slice(1)); const s = info.sessions.find((s) => s.id === n || s.name === n); if (s) show(s.id); });
