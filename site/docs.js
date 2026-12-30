const $ = (s) => document.querySelector(s);
for (const c of document.querySelectorAll(".code")) {
  const b = Object.assign(document.createElement("button"), { type: "button", className: "copy", textContent: "Copy" });
  b.onclick = async () => {
    const k = c.querySelector("code").cloneNode(true);
    k.querySelectorAll(".p").forEach((p) => p.remove());
    try { await navigator.clipboard.writeText(k.textContent.trimEnd()); b.textContent = "Copied"; } catch { b.textContent = "Couldn't copy"; }
    setTimeout(() => (b.textContent = "Copy"), 1500);
  };
  c.append(b);
}
const menu = $(".menu"), pages = $(".pages");
menu.onclick = () => menu.setAttribute("aria-expanded", String(pages.classList.toggle("open")));

// Search: every heading of the docs with what's under it, fetched when it's first needed.
const box = $(".find input"), list = $(".find ul");
let all = null, at = 0;
const load = async () => { if (!all) all = await (await fetch("search.json")).json(); };
function show() {
  const words = box.value.toLowerCase().split(/\s+/).filter(Boolean);
  list.hidden = !words.length || !all;
  if (list.hidden) return;
  const found = all.map((x) => {
    const h = (x.h + " " + x.p).toLowerCase(), t = x.t.toLowerCase();
    let n = 0;
    for (const w of words) { const s = h.includes(w) ? 10 : t.includes(w) ? 1 : 0; if (!s) return null; n += s; }
    return { x, n };
  }).filter(Boolean).sort((a, b) => b.n - a.n).slice(0, 8);
  at = 0;
  list.replaceChildren(...(found.length ? found.map(({ x }, i) => {
    const li = document.createElement("li"), a = Object.assign(document.createElement("a"), { href: x.u, textContent: x.h });
    a.setAttribute("aria-selected", String(!i));
    if (x.h !== x.p) a.append(Object.assign(document.createElement("small"), { textContent: x.p }));
    a.onclick = () => { list.hidden = true; };
    li.append(a);
    return li;
  }) : [Object.assign(document.createElement("li"), { className: "none", textContent: "Nothing found" })]));
}
box.onfocus = () => load().then(show, () => {});
box.oninput = () => load().then(show, () => {});
box.onkeydown = (e) => {
  const l = [...list.querySelectorAll("a")];
  if (e.key === "Escape") { box.value = ""; list.hidden = true; box.blur(); }
  else if (e.key === "Enter" && l[at]) { e.preventDefault(); l[at].click(); }
  else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && l.length) {
    e.preventDefault();
    at = (at + (e.key === "ArrowDown" ? 1 : l.length - 1)) % l.length;
    l.forEach((a, i) => a.setAttribute("aria-selected", String(i === at)));
    l[at].scrollIntoView({ block: "nearest" });
  }
};
addEventListener("click", (e) => { if (!e.target.closest(".find")) list.hidden = true; });
addEventListener("keydown", (e) => { if (e.key === "/" && !/INPUT|TEXTAREA/.test(document.activeElement.tagName)) { e.preventDefault(); box.focus(); } });
