{
  const $ = (s, b = document) => b.querySelector(s), $$ = (s, b = document) => [...b.querySelectorAll(s)];
  const app = $(".app"), hosts = JSON.parse($("#hosts").textContent), words = $("#words").dataset;
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  const tabs = $$("[role=tab]", app), pal = $("[data-pal]"), locked = $("[data-locked]"), find = $("#host");
  let now = "ssh", since = Date.now() - 872000, back = null;

  // Tabs. The list on the left, the protocol buttons beside the headline and the search open the same tabs.
  const open = (key, focus) => {
    if (!locked.hidden) unlock();
    now = key;
    for (const t of tabs) {
      const on = t.id === "t-" + key;
      t.setAttribute("aria-selected", on); t.tabIndex = on ? 0 : -1;
      $("#" + t.getAttribute("aria-controls")).hidden = !on;
      if (on) { const l = t.parentElement; l.scrollLeft = Math.max(0, t.offsetLeft - l.clientWidth / 2 + t.offsetWidth / 2); if (focus) t.focus({ preventScroll: true }); }
    }
    for (const b of $$(".tree [data-open]")) b.classList.toggle("on", b.dataset.open === key);
    for (const b of $$(".chips [data-open]")) b.setAttribute("aria-pressed", b.dataset.open === key);
    const h = hosts[key];
    $("[data-host]").textContent = h.name; $("[data-addr]").textContent = h.addr; $("[data-proto]").textContent = h.proto; $("[data-end]").textContent = h.end;
    $("[data-ms]").hidden = key === "serial";
    since = Date.now() - 4000 - 1000 * Math.floor(Math.random() * 900);
    tick();
  };
  tabs.forEach((t, i) => {
    t.addEventListener("click", () => open(t.id.slice(2)));
    t.addEventListener("keydown", e => {
      const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault(); open(tabs[(to + tabs.length) % tabs.length].id.slice(2), true);
    });
  });
  for (const b of $$("[data-open]")) b.addEventListener("click", () => {
    if (pal.contains(b)) closePal();
    open(b.dataset.open);
    if (b.closest(".chips") && app.getBoundingClientRect().top > innerHeight * 0.7) app.scrollIntoView({ behavior: calm.matches ? "auto" : "smooth", block: "center" });
  });

  // Search, as with Ctrl+K in the app. The shortcut works while the model has the focus or the mouse.
  const rows = $$("[data-open]", pal);
  const filter = () => { const q = find.value.trim().toLowerCase(); rows.forEach(b => b.hidden = !b.textContent.toLowerCase().includes(q)); mark(rows.find(b => !b.hidden)); $("p", pal).hidden = rows.some(b => !b.hidden); };
  const mark = b => rows.forEach(x => x.classList.toggle("on", x === b));
  const openPal = () => { if (!locked.hidden) return; back = document.activeElement; pal.hidden = false; find.value = ""; filter(); find.focus({ preventScroll: true }); };
  const closePal = () => { pal.hidden = true; if (back && back.isConnected) back.focus({ preventScroll: true }); };
  for (const b of $$("[data-find]")) b.addEventListener("click", openPal);
  find.addEventListener("input", filter);
  pal.addEventListener("click", e => { if (e.target === pal) closePal(); });
  pal.addEventListener("keydown", e => {
    const seen = rows.filter(b => !b.hidden), at = seen.findIndex(b => b.classList.contains("on"));
    if (e.key === "Escape") closePal();
    else if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); mark(seen[(at + (e.key === "ArrowDown" ? 1 : -1) + seen.length) % seen.length]); }
    else if (e.key === "Enter" && e.target === find) { e.preventDefault(); if (seen[at]) seen[at].click(); }
  });
  addEventListener("keydown", e => {
    if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k" && (app.contains(document.activeElement) || app.matches(":hover"))) { e.preventDefault(); pal.hidden ? openPal() : closePal(); }
  });

  // Vault
  const inside = $$(".side, .tabbar, .work, .status", app);
  const lock = () => { locked.hidden = false; inside.forEach(x => x.inert = true); $("[data-unlock]").focus({ preventScroll: true }); };
  const unlock = () => { locked.hidden = true; inside.forEach(x => x.inert = false); since = Date.now(); $("[data-lock]").focus({ preventScroll: true }); };
  $("[data-lock]").addEventListener("click", lock);
  $("[data-unlock]").addEventListener("click", unlock);

  // A small shell with a few answers
  const shell = $("[data-shell]"), out = $("[data-out]"), cmd = $("#cmd"), prompt = $(".line span").innerHTML;
  const two = n => String(n).padStart(2, "0");
  const answers = {
    help: () => "Sample shell: uptime, free -h, df -h, ls,\nwhoami, hostname, date, psql -l, clear",
    uptime: () => { const d = new Date(); return ` ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())} up 221 days,  2 users,\n load average: 0.84, 0.71, 0.66`; },
    "free -h": () => "        total   used   free  avail\nMem:     15Gi  7.2Gi  1.9Gi  8.1Gi\nSwap:   4.0Gi   16Mi  4.0Gi",
    "df -h": () => "Filesystem  Size  Used Avail Use% Mounted\n/dev/sda2    98G   31G   62G  34% /\n/dev/sdb1   1.8T  1.1T  640G  64% /data",
    ls: () => "backup.sh  notes.md  pg_hba.conf.bak",
    whoami: () => "admin", hostname: () => "prod-db-01", date: () => new Date().toString().split(" (")[0],
    "psql -l": () => " Name   | Owner | Encoding\n--------+-------+---------\n orders | app   | UTF8\n stock  | app   | UTF8",
  };
  const say = (text, first) => { const d = document.createElement("div"); if (first) d.innerHTML = prompt; d.append(text); out.append(d); };
  const run = line => {
    const c = line.trim().replace(/\s+/g, " ");
    if (c === "clear") out.textContent = "";
    else { say(line, true); if (c) say(Object.hasOwn(answers, c) ? answers[c]() : `${c.split(" ")[0]}: command not found`); }
    while (out.children.length > 40) out.firstChild.remove();
    shell.scrollTop = shell.scrollHeight;
  };
  shell.addEventListener("submit", e => { e.preventDefault(); run(cmd.value); cmd.value = ""; });
  shell.addEventListener("click", e => { if (e.target.closest(".hint button")) run(e.target.textContent); if (!getSelection().toString()) cmd.focus({ preventScroll: true }); });
  cmd.addEventListener("keydown", e => { if (e.key === "Enter") { e.preventDefault(); shell.requestSubmit(); } });

  // Download of a file in the SFTP panel
  const move = $("[data-move]"), fill = $("u", move), pct = $("em", move);
  $("button", move).addEventListener("click", () => {
    if (move.dataset.busy) return; move.dataset.busy = 1; let v = 0;
    const step = () => { v = Math.min(100, v + 3 + Math.random() * 6); fill.style.width = v + "%"; pct.textContent = v < 100 ? Math.floor(v) + "%  48 MB/s" : words.copied; if (v < 100) setTimeout(step, 90); else delete move.dataset.busy; };
    step();
  });

  // Moving numbers, only while the window is on screen
  let seen = true;
  new IntersectionObserver(e => { seen = e[0].isIntersecting; }).observe(app);
  const tick = () => {
    const s = Math.max(0, Math.floor((Date.now() - since) / 1000));
    $("[data-time]").textContent = [s / 3600, s / 60 % 60, s % 60].map(n => two(Math.floor(n))).join(":");
    const d = new Date(); $("[data-clock]").textContent = two(d.getHours()) + ":" + two(d.getMinutes());
  };
  tick(); setInterval(() => { if (seen && !document.hidden && locked.hidden) tick(); }, 1000);
  const near = (v, by, lo, hi) => Math.min(hi, Math.max(lo, v + (Math.random() - 0.5) * by));
  setInterval(() => {
    if (!seen || document.hidden || calm.matches || !locked.hidden) return;
    $("[data-ms]").textContent = Math.round(near(12, 4, 10, 15)) + " ms";
    if (now !== "ssh") return;
    for (const m of $$(".meter")) { const small = m.dataset.m.length > 1, e = $("em", m), v = near(parseFloat(e.textContent), small ? 0.3 : 14, small ? 0.2 : 6, small ? 47 : 72); e.textContent = v.toFixed(1) + "%"; $("u", m).style.width = v + "%"; }
    const cells = $$("[data-cpu]"), next = cells.map(c => near(parseFloat(c.textContent), 3, 0, 44)).sort((a, b) => b - a);
    cells.forEach((c, i) => c.textContent = next[i].toFixed(1));
  }, 1600);
}
