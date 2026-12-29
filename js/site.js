// RustRemote site: the trial in the first screen, the sample equipment room under it, and the tabs of the tools.
{
const W = JSON.parse(document.getElementById("words").textContent), ROOT = document.body.dataset.root;   // the words of this page's language; where css/, img/ and app/ are
const $ = s => document.querySelector(s);
const still = matchMedia("(prefers-reduced-motion: reduce)").matches, fine = matchMedia("(pointer: fine)").matches;
const narrow = matchMedia("(max-width: 640px)").matches;   // decided once: on a phone the app starts with its host list closed
const two = matchMedia("(min-width: 1340px) and (min-height: 840px)");   // tall enough for the window and the cabinets beside the full task list, see site.css
const app = $("#app"), view = $("#view"), win = $("#win"), stage = $("#try"), svg = $("#cables"), live = $("#live"), trunk = $("#trunk");

// ---- the sample machines: the same ones the app lists. id, protocol, its short name, address, kind of front plate, cabinet ----
const DEVS = [["web-01", "ssh", "SSH", "192.0.2.11", "srv", "a"], ["web-02", "ssh", "SSH", "192.0.2.12", "srv", "a"], ["db-01", "ssh", "SSH", "192.0.2.21", "srv", "a"],
  ["app-01", "ssh", "SSH", "198.51.100.21", "srv", "a"], ["dc-01", "rdp", "RDP", "192.0.2.41", "srv", "a"], ["files-01", "rdp", "RDP", "192.0.2.32", "srv", "a"],
  ["sw-core-01", "ssh", "SSH", "192.0.2.2", "sw", "b"], ["sw-access-01", "ssh", "SSH", "192.0.2.4", "sw", "b"], ["sw-lab-01", "serial", W.serial, "COM3", "sw", "b"],
  ["desktop-01", "vnc", "VNC", "198.51.100.41", "pc", "b"], ["docker-01", "ssh", "SSH", "198.51.100.22", "srv", "b", 1]];
const unit = ([id, p, label, addr, k, , dead]) => `<button type="button" class="u${dead ? " dead" : ""}" data-id="${id}" data-p="${p}" data-k="${k}" aria-pressed="false" aria-label="${id}, ${label}, ${dead ? W.dead : addr}: ${W.openIt}"><i class="ear"></i><span class="led"></span><b>${id}</b><u>${label}</u><small>${dead ? W.deadShort : addr}</small><i class="fx"></i><i class="sok"></i></button>`;
for (const c of ["a", "b"]) { const list = DEVS.filter(d => d[5] === c); $(c === "a" ? "#cabA" : "#cabB").innerHTML = list.map(unit).join("") + '<div class="u blank" aria-hidden="true"></div>'.repeat(6 - list.length); }
const el = id => stage.querySelector(`.u[data-id="${id}"]`);

// ---- messages to and from the app ----
let ready = false, queue = [];
const send = m => { if (ready) app.contentWindow.postMessage({ rr: 1, ...m }, "*"); else queue.push(m); };
const open = new Map();   // host -> its open sessions
const say = () => { const n = [...open.values()].filter(s => s.size).length; live.textContent = n ? (n === 1 ? W.one : W.many.replace("{n}", n)) : W.none; };
const light = id => { const on = !!open.get(id)?.size, d = el(id); if (!d) return; d.classList.toggle("on", on); d.setAttribute("aria-pressed", on); svg.querySelector(`[data-id="${id}"]`)?.classList.toggle("on", on); say(); };
const flash = (node, cls, ms) => { if (!node) return; node.classList.add(cls); setTimeout(() => node.classList.remove(cls), ms); };
// The window comes into sight when something is opened in it from elsewhere on the page.
// The keyboard goes to the app first: its menus close when its window loses focus, so nothing may take focus after they open.
// From far down the page the jump is made at once, and the window is marked for a moment so the eye finds it.
const reveal = top => { if (fine) app.focus({ preventScroll: true }); const r = view.getBoundingClientRect();
  if (top) { stage.scrollIntoView({ behavior: "instant", block: "start" }); win.classList.remove("hi"); void win.offsetWidth; win.classList.add("hi"); }
  else if (win.getBoundingClientRect().top < 62 || r.bottom > innerHeight + 40) win.scrollIntoView({ behavior: still ? "instant" : "smooth", block: "nearest" }); };   // 62: just under the fixed header

// ---- things to try; each is ticked by what really happens in the app ----
const GO = {
  ssh: () => send({ do: "open", id: "web-01" }),
  cmd: () => { send({ do: "open", id: "web-01" }); send({ do: "type", id: "web-01", text: "uptime\r" }); },
  rdp: () => send({ do: "open", id: "files-01" }),
  search: () => send({ do: "key", key: "k", code: "KeyK", ctrl: 1 }),
  files: () => send({ do: "files" }),
  look: () => send({ do: "look" }) };
const TASKS = W.tasks.map(([k, t, s, n]) => ({ k, t, s, n, go: GO[k], wide: k === "files" })).filter(k => !(narrow && k.wide));   // a phone has no room for two panels side by side
const END = W.end;
const tasks = $("#tasks"), done = new Set(), ctext = $("#ctext"), cshow = $("#cshow"), prog = $("#prog"), what = $("#what");
tasks.innerHTML = TASKS.map(k => `<li><button type="button" data-t="${k.k}"><i></i><span><b>${k.t}</b><small>${k.s}</small></span><em>${W.show}</em></button></li>`).join("");
let hintTimer = 0;
const next = () => TASKS.find(k => !done.has(k.k));
const coach = () => { const k = next(); clearTimeout(hintTimer);
  tasks.querySelectorAll("button").forEach(b => b.classList.toggle("cur", b.dataset.t === k?.k));
  ctext.innerHTML = k ? (narrow && k.n) || k.t : END; cshow.hidden = !k; prog.textContent = `${done.size} / ${TASKS.length}`;
  what.textContent = W.what; let fin = $(".fin"); if (!k && !fin) { fin = document.createElement("p"); fin.className = "fin"; fin.innerHTML = END; tasks.after(fin); } else if (k) fin?.remove(); };
// A line about the tool that was just opened; the next thing to try comes back after a while.
const hint = text => { clearTimeout(hintTimer); ctext.textContent = what.textContent = text; cshow.hidden = true; hintTimer = setTimeout(coach, 9000); };
let tour = 0;   // while a tool is being opened for the visitor, what it opens on the way is not counted as theirs
const tick = key => { const b = tasks.querySelector(`[data-t="${key}"]`); if (!b || done.has(key) || Date.now() < tour) return; done.add(key); b.classList.add("ok"); b.setAttribute("aria-label", b.querySelector("b").textContent + W.done); coach(); };
const run = k => { if (!k) return; reveal(); k.go(); };
tasks.addEventListener("click", e => { const b = e.target.closest("[data-t]"); if (b) run(TASKS.find(k => k.k === b.dataset.t)); });
cshow.addEventListener("click", () => run(next()));
// The search shortcut the page asks for works from anywhere on it, not only once the app has the keyboard.
addEventListener("keydown", e => { if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") { e.preventDefault(); reveal(); send({ do: "key", key: "k", code: "KeyK", ctrl: 1 }); } });
stage.addEventListener("click", e => { const d = e.target.closest("button.u"); if (d) { reveal(); send({ do: "open", id: d.dataset.id }); } });

addEventListener("message", e => { const m = e.data; if (!m || !m.rr || e.source !== app.contentWindow) return;
  if (m.ev === "ready") { ready = true; $("#poster").hidden = true; clearTimeout(late); queue.splice(0).forEach(send); }
  if (m.ev === "open") { if (!open.has(m.id)) open.set(m.id, new Set()); open.get(m.id).add(m.sid); light(m.id); tick(m.kind === "terminal" ? "ssh" : "rdp"); }
  if (m.ev === "close") { open.get(m.id)?.delete(m.sid); light(m.id); }
  if (m.ev === "command") { tick("cmd"); flash(el(m.id), "blink", 170); }
  if (m.ev === "fail") flash(svg.querySelector(`[data-id="${m.id}"]`), "bad", 1500);
  if (m.ev === "search") tick("search");
  if (m.ev === "files") tick("files");
  if (m.ev === "look") tick("look");
  if (m.ev === "shown") tour = Date.now() + 700;
  if (m.ev === "copied") hint(W.copied.replace("{name}", m.name));
});
// No answer from the app: show a picture of it instead of an empty frame.
let late = 0;
const start = () => { ready = false; queue = []; open.forEach((s, id) => { s.clear(); light(id); }); done.clear(); tasks.querySelectorAll(".ok").forEach(b => { b.classList.remove("ok"); b.removeAttribute("aria-label"); }); coach(); say();
  clearTimeout(late); late = setTimeout(() => { if (!ready) $("#poster").hidden = false; }, 20000);
  app.src = "about:blank"; setTimeout(() => { app.src = ROOT + "app/index.html#lang=" + document.documentElement.lang + "&look=neon" + (narrow ? "&side=0" : ""); }, 30); };
$("#again").addEventListener("click", start);

// ---- the window keeps the proportions of a desktop window; on a narrow screen it is scaled ----
// Its height leaves the first screen room for the plugs under it: beside the task list the cabinets show as well, under the headline the window takes what is left.
const fit = () => { const cw = view.clientWidth, vw = Math.max(cw, narrow ? 540 : 920), s = cw / vw, top = view.getBoundingClientRect().top + scrollY;
  const h = narrow ? Math.max(330, Math.min(460, innerHeight * .54)) : two.matches ? Math.max(460, vw / 1.9, Math.min(680, innerHeight - 408)) : Math.max(420, Math.min(680, innerHeight - top - 64)), vh = Math.round(h / s);
  app.style.width = vw + "px"; app.style.height = vh + "px"; app.style.transform = s < 1 ? `scale(${s})` : ""; view.style.height = Math.round(vh * s) + "px"; };

// ---- cables: from the window down a tray between the cabinets, each one turning off into its own machine ----
const f = n => n.toFixed(1);
const cables = () => { const R = stage.getBoundingClientRect(), W = win.getBoundingClientRect(), T = trunk.getBoundingClientRect();
  const A = [...$("#cabA").querySelectorAll("button.u")], B = [...$("#cabB").querySelectorAll("button.u")], n = A.length + B.length, thin = T.width < 70;
  const pitch = Math.min(7.6, (T.width - (thin ? 10 : 22)) / (n - 1)), spread = Math.min(thin ? 13 : 27, (W.width - 60) / (n - 1)), sw = thin ? 2.2 : 3.4;
  const cx = T.left - R.left + T.width / 2, y0 = W.bottom - R.top, yt = T.top - R.top, h = yt - y0;
  // The top machine of a cabinet takes the lane next to it, so that no cable crosses another.
  const one = (u, lane, dir) => { const s = u.querySelector(".sok").getBoundingClientRect(), y = s.top - R.top + s.height / 2, k = lane - (n - 1) / 2, gx = cx + k * pitch, sx = cx + k * spread;
    const ex = (dir < 0 ? s.right : s.left) - R.left, r = Math.min(7, Math.abs(ex - gx) / 2);
    const d = `M${f(sx)} ${f(y0 - 3)}C${f(sx)} ${f(y0 + h * .62)} ${f(gx)} ${f(yt - h * .62)} ${f(gx)} ${f(yt)}V${f(y - r)}Q${f(gx)} ${f(y)} ${f(gx + dir * r)} ${f(y)}H${f(ex)}`;
    return `<g data-id="${u.dataset.id}" class="${u.classList.contains("on") ? "on" : ""}" style="--c:var(--${u.dataset.p})"><path class="cs" d="${d}" stroke-width="${sw + 2}" transform="translate(2 3)"/><path class="cb" d="${d}" stroke-width="${sw}"/><path class="cc" pathLength="1" d="${d}" stroke-width="${sw}"/><path class="cf" d="${d}" stroke-width="${Math.max(1, sw - 2)}"/><rect x="${f(sx - 5)}" y="${f(y0 - 2)}" width="10" height="7" rx="1.5"/></g>`; };
  svg.innerHTML = A.map((u, i) => one(u, i, -1)).join("") + B.map((u, j) => one(u, n - 1 - j, 1)).join(""); };
const lay = () => { fit(); cables(); };
new ResizeObserver(lay).observe(stage); addEventListener("resize", lay); (document.fonts?.ready || Promise.resolve()).then(lay);
start(); lay();

// ---- tools: a picture of each, and a button that opens the same thing in the window above ----
const TOOLS = W.tools;   // name, what the picture shows, its width and height, what to say once it is open
const tabs = $("#tabs"), img = $("#shotimg"); let tool = 0;
const pick = (i, focus) => { const t = TOOLS[tool = i]; [...tabs.children].forEach((b, k) => { b.setAttribute("aria-selected", k === i); b.tabIndex = k === i ? 0 : -1; }); img.src = `${ROOT}img/${t[0]}-${document.documentElement.lang}.webp`; img.width = t[2]; img.height = t[3]; img.alt = t[1]; if (focus) tabs.children[i].focus(); };
pick(0);
tabs.addEventListener("click", e => { const b = e.target.closest("[data-i]"); if (b) pick(+b.dataset.i); });
tabs.addEventListener("keydown", e => { const d = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key]; if (!d) return; e.preventDefault(); pick((tool + d + TOOLS.length) % TOOLS.length, true); });
$("#trytool").addEventListener("click", () => { const t = TOOLS[tool]; reveal(true); tour = Date.now() + 15000; send({ do: "tool", name: t[0] }); hint(t[4]); });
}
