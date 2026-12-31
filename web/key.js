"use strict";
// Puts an API key in on this machine, and on others when the link says so: #<ticket>, then &also=<address>/<ticket> for
// each of those. The key goes from here straight to each of them. A ticket is good for that and nothing else, once.
const $ = (s) => document.querySelector(s);
const el = (t, text, cls) => { const e = document.createElement(t); if (text != null) e.textContent = text; if (cls) e.className = cls; return e; };
const [mine, ...also] = location.hash.slice(1).split("&also=");
const places = [{ at: location.origin, ticket: mine }];
for (const a of also) {
  let u = null;
  try { u = new URL(decodeURIComponent(a)); } catch {}
  const ticket = u && u.pathname.slice(1);
  if (u && /^[0-9a-f]{48}$/.test(ticket) && (u.protocol === "https:" || (u.protocol === "http:" && u.hostname === "127.0.0.1")) && !places.some((p) => p.at === u.origin)) places.push({ at: u.origin, ticket });
}
// As plain text, so a browser needn't first ask whether it may.
const ask = async (p, what, body) => {
  let r;
  try { r = await fetch(p.at + "/api/" + what, { method: "POST", body: JSON.stringify({ ticket: p.ticket, ...body }), headers: { "Content-Type": "text/plain" }, credentials: "omit", referrerPolicy: "no-referrer" }); } catch { throw new Error("It can't be reached from this browser."); }
  const a = await r.json().catch(() => ({ error: "It gave no answer that makes sense; its afk may be an older one." }));
  if (a.error) throw new Error(a.error);
  return a;
};
const upper = (s) => s[0].toUpperCase() + s.slice(1);
function draw() {
  $("ul").replaceChildren(...places.map((p) => {
    const li = el("li", null, p.done ? "ok" : p.err ? "no" : ""), i = p.info;
    const does = !i ? "" : i.here && i.ends ? "in place of the key ending in " + i.ends : i.here ? "in place of the login of " + i.account : "a new account" + (i.account ? ", " + i.account : "");
    li.append(el("b", i ? i.host : new URL(p.at).hostname), el("span", p.done ? "Saved" : p.busy ? "Testing…" : p.off ? "Left out" : p.err ? "Not saved" : ""), el("small", new URL(p.at).host + (does ? " · " + does : "")));
    if (p.err) li.append(el("small", p.err, "why"));
    if (p.done) li.append(el("small", (p.info.account === p.done.account ? "" : "The account is called " + p.done.account + ". ") + p.done.said));
    return li;
  }));
}
const over = (t) => { $("form").hidden = true; $("#end").hidden = false; $("#end").textContent = t; };
async function start() {
  // Only a link this machine gave gets as far as a place to type a key.
  try { places[0].info = await ask(places[0], "key-for"); } catch (e) { $("#how").textContent = e.message + " Get a new one where you got this one."; return; }
  const kind = places[0].info.kind, maker = kind === "claude" ? "Anthropic" : "OpenAI";
  document.title = $("h1").textContent = (kind === "claude" ? "Claude" : "Codex") + " API key";
  $("#how").textContent = (places.length > 1 ? "Each machine asks " : "This machine asks ") + maker + " whether the key works before it changes anything, and keeps it where only you can read it. It goes there straight from this browser.";
  await Promise.all(places.slice(1).map(async (p) => { try { p.info = await ask(p, "key-for"); if (p.info.kind !== kind) throw new Error("This link is for another kind of key."); } catch (e) { p.err = e.message; p.off = true; } }));
  $("ul").hidden = $("form").hidden = false;
  draw();
  $("#key").focus();
}
$("#see").onclick = () => { const on = $("#key").classList.toggle("seen"); $("#see").textContent = on ? "Hide" : "Show"; $("#see").setAttribute("aria-pressed", String(on)); };
$("form").onsubmit = async (e) => {
  e.preventDefault();
  const key = $("#key").value.trim(), go = $("form .main"), to = places.filter((p) => !p.done && !p.off);
  if (!key || go.disabled) return $("#key").focus();
  go.disabled = $("#key").disabled = true; go.textContent = "Testing…";
  for (const p of to) { p.busy = true; p.err = ""; }
  draw();
  await Promise.all(to.map(async (p) => { try { p.done = await ask(p, "key-put", { key }); } catch (x) { p.err = x.message; } p.busy = false; draw(); }));
  go.disabled = $("#key").disabled = false; go.textContent = "Test and save";
  if (places.some((p) => !p.done && !p.off)) return $("#key").focus();
  $("#key").value = "";
  history.replaceState(null, "", "/key");
  over((places.some((p) => p.off) ? "Done, but not on the machines that were left out." : "Done.") + " You can close this page.");
};
start();
