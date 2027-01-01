// Browser trial of RustRemote: the real interface, with sample servers that answer from this file.
// Nothing here connects anywhere. Loaded after mock8.js, ext.js and ext35.js, before the app itself.
(() => {
const T = window.__TAURI_INTERNALS__, old = T.invoke, tr = window.__lang === "tr";
const enc = s => [...new TextEncoder().encode(s)], sleep = ms => new Promise(r => setTimeout(r, ms));
const until = (f, ms = 5000) => new Promise(res => { const t0 = Date.now(), go = () => { let v; try { v = f(); } catch (e) {} if (v || Date.now() - t0 > ms) res(v || null); else setTimeout(go, 70); }; go(); });
const tell = m => { try { parent.postMessage({ rr: 1, ...m }, "*"); } catch (e) {} };
// ---- inside a page: the app scrolls its own lists and tab strip, never the page around it ----
// scrollIntoView and focus() also scroll every frame above them, which would pull the page out from under the reader
// each time a tab opens. Here both stop at the app's own document.
const calmly = matchMedia("(prefers-reduced-motion: reduce)");
const near = (lo, hi, plo, phi) => lo < plo && hi > phi ? 0 : lo < plo ? (hi - lo > phi - plo ? hi - phi : lo - plo) : hi > phi ? (hi - lo > phi - plo ? lo - plo : hi - phi) : 0;
const move = (how, lo, hi, plo, phi) => how === "start" ? lo - plo : how === "end" ? hi - phi : how === "center" ? (lo + hi - plo - phi) / 2 : near(lo, hi, plo, phi);
const reach = function (arg) {
  const o = arg === false ? { block: "end" } : arg && typeof arg === "object" ? arg : {};
  const block = o.block || "start", inline = o.inline || "nearest", behavior = o.behavior === "smooth" && !calmly.matches ? "smooth" : "instant";
  for (let p = this.parentElement; p; p = p.parentElement) {
    const cs = getComputedStyle(p), y = p.scrollHeight > p.clientHeight && !/visible|clip/.test(cs.overflowY), x = p.scrollWidth > p.clientWidth && !/visible|clip/.test(cs.overflowX);
    if (!x && !y) continue;
    const root = p === document.scrollingElement, a = this.getBoundingClientRect(), b = p.getBoundingClientRect(), t = root ? 0 : b.top + p.clientTop, l = root ? 0 : b.left + p.clientLeft;
    const top = y ? move(block, a.top, a.bottom, t, t + p.clientHeight) : 0, left = x ? move(inline, a.left, a.right, l, l + p.clientWidth) : 0;
    if (Math.abs(top) >= 1 || Math.abs(left) >= 1) p.scrollBy({ top, left, behavior });
  }
};
Element.prototype.scrollIntoView = reach;
const focus0 = HTMLElement.prototype.focus;
HTMLElement.prototype.focus = function (o) { focus0.call(this, { ...o, preventScroll: true }); if (!o?.preventScroll) reach.call(this, { block: "nearest", inline: "nearest" }); };

const G = s => `\x1b[1;32m${s}\x1b[0m`, B = s => `\x1b[1;34m${s}\x1b[0m`, D = s => `\x1b[2m${s}\x1b[0m`;
const conf = window.__conf.trimEnd().split("\n");
// The app's own words for what the page around the trial opens by name.
const L = tr ? { pal: "Bağlantı veya komut ara", scan: "IP tarayıcı", config: "Cihaz yapılandırma yedekleri", diff: "Farkı göster", smb: "Sunucular arasında kopyala (SMB)", look: "Tema ve görünüm", services: "Servisler ve loglar: ", hide: "Yan paneli gizle" }
  : { pal: "Search connections or commands", scan: "IP scanner", config: "Device configuration backups", diff: "Show changes", smb: "Copy between servers (SMB)", look: "Theme and look", services: "Services and logs: ", hide: "Hide sidebar" };

// ---- sample Linux servers ----
const LINUX = {
  "web-01": { user: "deploy", dir: "~/www", role: "nginx", files: { "index.html": ["<!doctype html>"], "robots.txt": ["User-agent: *"], "deploy.sh": ["#!/bin/sh", "rsync -a build/ releases/$(date +%F)/"], "config/nginx.conf": conf },
    ls: [B("assets") + "     " + G("deploy.sh") + "   " + B("releases") + "    " + B("config"), "bundle.js  index.html  robots.txt  " + B("logs"), "styles.css"] },
  "web-02": { user: "deploy", dir: "~/www", role: "nginx", files: { "config/nginx.conf": conf }, ls: [B("assets") + "  " + B("config") + "  index.html  " + B("logs")] },
  "db-01": { user: "admin", dir: "~", role: "postgresql@17-main", files: { "backup.conf": ["target=/data/backup", "keep=14"] }, ls: ["backup.conf  " + B("scripts")] },
  "app-01": { user: "admin", dir: "~", role: "docker", boxes: true, files: {}, ls: [B("app") + "  " + B("logs")] },
};
// The containers of app-01, for the Docker window and `docker ps`. One of them is ill on purpose: those stand at the top.
const box = (k, name, image, state, health, code, span, text) => ({ id: (k + "4c1e7a90b2d8").repeat(6).slice(0, 64), name, image, text, state, health, code, span });
const BOXES = [
  box("a1", "shop-api", "shop/api:stable", "running", "healthy", null, [3, "day"], "Up 3 days (healthy)"),
  box("b2", "shop-db", "postgres:17", "running", "healthy", null, [3, "week"], "Up 3 weeks (healthy)"),
  box("c3", "shop-proxy", "nginx:stable", "running", null, null, [3, "week"], "Up 3 weeks"),
  box("d4", "shop-cache", "redis:8", "running", null, null, [3, "week"], "Up 3 weeks"),
  box("e5", "shop-worker", "shop/worker:stable", "running", "unhealthy", null, [2, "hour"], "Up 2 hours (unhealthy)"),
  box("f6", "backup-job", "shop/backup:stable", "exited", null, 0, [9, "hour"], "Exited (0) 9 hours ago"),
];
const LOGS = {
  "shop-worker": ["worker started, queue=mail", "job 1841 done in 212 ms", "job 1842 done in 198 ms", "WARN  queue is slow to answer (3.1 s)", "ERROR health check failed: queue timed out", "retry 1 of 5", "retry 2 of 5"],
  "shop-api": ["listening on :8080", "GET /health 200 1 ms", "GET /products 200 14 ms", "POST /cart 201 22 ms", "GET /health 200 1 ms"],
  "shop-db": ["database system is ready to accept connections", "checkpoint starting: time", "checkpoint complete: wrote 118 buffers"],
  "shop-proxy": ['192.0.2.21 "GET / HTTP/1.1" 200 1532', '192.0.2.21 "GET /styles.css HTTP/1.1" 200 26214'],
  "shop-cache": ["Ready to accept connections tcp", "Background saving started", "Background saving terminated with success"],
  "backup-job": ["backup started", "database dump: 214 MB", "backup finished"] };
const inBox = d => { const b = BOXES.find(x => x.id === d.container) ?? BOXES[0], P = "root@" + b.id.slice(0, 12) + ":/# ";
  if (!d.shell) { const now = Date.now(), l = (LOGS[b.name] ?? []).slice(-(d.lines || 200)); return { P: "", run: () => [], mute: true, hello: l.map((x, i) => (d.times ? new Date(now - (l.length - i) * 7000).toISOString() + " " : "") + x) }; }
  return { P, run: line => { const c = line.trim().split(/\s+/)[0]; return !c ? [] : c === "ls" ? ["app  bin  etc  home  tmp  usr  var"] : c === "whoami" ? ["root"] : c === "hostname" ? [b.id.slice(0, 12)] : c === "pwd" ? ["/"] : [`${d.shell}: ${c}: command not found` + (tr ? "  (örnek container: ls, pwd, hostname)" : "  (sample container: ls, pwd, hostname)")]; }, hello: [D(tr ? "Örnek container, yanıtlar bu sayfadan." : "Sample container, answered by this page.")] }; };
// A host that is switched off, as the list already says: the app shows what it shows for any server that does not answer.
const DEAD = new Set(["docker-01"]);
const linux = (id, h) => {
  const P = G(`${h.user}@${id}`) + ":" + B(h.dir) + "$ ";
  const help = tr ? ["Bu bir örnek sunucu, yanıtlar tarayıcınızda üretilir. Deneyebilecekleriniz:", "  ls   cat config/nginx.conf   uptime   df -h   free -h", "  systemctl is-active " + h.role + "   hostname   whoami   date   clear   exit"]
    : ["This is a sample server; the answers are made in your browser. Try:", "  ls   cat config/nginx.conf   uptime   df -h   free -h", "  systemctl is-active " + h.role + "   hostname   whoami   date   clear   exit"];
  const run = line => {
    if (h.boxes && /^(sudo )?docker (ps|container ls)\b/.test(line.trim())) return ["CONTAINER ID   IMAGE                STATUS                      NAMES", ...BOXES.filter(b => b.state === "running" || / -\w*a/.test(line)).map(b => b.id.slice(0, 12) + "   " + b.image.padEnd(18) + "   " + b.text.padEnd(25) + "   " + b.name)];
    const [c, ...a] = line.trim().split(/\s+/), arg = a.join(" ");
    switch (c) {
      case "help": case "yardim": case "yardım": case "?": return help;
      case "ls": case "ll": case "dir": return h.ls;
      case "pwd": return ["/home/" + h.user + h.dir.slice(1)];
      case "whoami": return [h.user];
      case "hostname": return [id];
      case "date": return [new Date().toString().replace(/ \(.*/, "")];
      case "uptime": return [" " + new Date().toTimeString().slice(0, 8) + " up 221 days,  2:10,  1 user,  load average: 0.08, 0.05, 0.01"];
      case "uname": return ["Linux " + id + " 6.8.0-generic x86_64 GNU/Linux"];
      case "df": return ["Filesystem  Size  Used Avail Use% Mounted on", "/dev/sda1    78G   21G   54G  28% /", "/dev/sdb1   1.8T  1.1T  640G  64% /data"];
      case "free": return ["        total   used   free  shared  available", "Mem:     15Gi  7.2Gi  1.9Gi   212Mi      8.1Gi", "Swap:   4.0Gi   16Mi  4.0Gi"];
      case "systemctl": { const s = unitsOf(id).find(x => x.name === (a[1] ?? "").replace(/\.service$/, "")); if (/^(is-active|status)$/.test(a[0])) return [s ? { running: "active", stopped: "inactive", restarting: "activating" }[s.state] : "inactive"];
        return [tr ? "burada yalnızca is-active var; servisler için listede sağ tık: Araçlar > Servisler ve loglar" : "only is-active works here; for services right-click the host: Tools > Services and logs"]; }
      case "echo": return [arg];
      case "cat": case "less": case "more": case "head": case "tail": {
        const f = a.filter(x => !x.startsWith("-") && isNaN(x))[0]; if (!f) return [];
        return h.files[f] || h.files[f.replace(/^\.\//, "")] || [`${c}: ${f}: No such file or directory`]; }
      case "curl": return ["HTTP/1.1 200 OK", "Server: nginx", "Content-Type: text/html"];
      case "ping": return [`PING ${arg || "192.0.2.1"}: 56 data bytes`, "64 bytes: icmp_seq=0 ttl=64 time=0.412 ms", "64 bytes: icmp_seq=1 ttl=64 time=0.388 ms", "2 packets transmitted, 2 received, 0% packet loss"];
      case "sudo": return [tr ? "örnek sunucuda sudo yok" : "no sudo on a sample server"];
      case "": return [];
      default: return [`bash: ${c}: command not found` + (tr ? "  (liste için: help)" : "  (for a list: help)")];
    }
  };
  return { P, run, hello: tr ? [D("Örnek sunucu, yanıtlar bu sayfadan."), D("Deneyin: ls, uptime, help")] : [D("Sample server, answered by this page."), D("Try: ls, uptime, help")] };
};

// ---- sample switches (Cisco-like) ----
const cisco = id => {
  const P = () => id + "#";
  const brief = ["Interface              IP-Address      OK? Method Status   Protocol", "Vlan10                 192.0.2.2       YES NVRAM  up       up", "Vlan20                 198.51.100.2    YES NVRAM  up       up", "GigabitEthernet1/0/1   unassigned      YES unset  up       up", "GigabitEthernet1/0/2   unassigned      YES unset  up       up", "GigabitEthernet1/0/3   unassigned      YES unset  admin    down"];
  const status = ["Port      Name         Status       Vlan   Duplex  Speed Type", "Gi1/0/1   sw-access-01 connected    trunk  a-full a-1000 10/100/1000BaseTX", "Gi1/0/2   files-01     connected    10     a-full a-1000 10/100/1000BaseTX", "Gi1/0/3                disabled     1        auto   auto 10/100/1000BaseTX", "Gi1/0/4   printer-02   notconnect   20       auto   auto 10/100/1000BaseTX"];
  const help = ["  show version             show ip interface brief", "  show interfaces status   show vlan brief", "  ping 192.0.2.32          exit"];
  const run = line => {
    const l = line.trim().toLowerCase().replace(/\s+/g, " ");
    if (!l) return [];
    if (l === "?" || l === "help") return help;
    if (/^terminal length/.test(l)) return [];
    if (/^(conf|configure|wr|write|copy|reload|erase|delete)\b/.test(l)) return [tr ? "% Örnek cihazda yapılandırma kapalı" : "% Configuration is off on a sample device"];
    if (/^sh(ow)? ver/.test(l)) return ["Cisco IOS XE Software, Catalyst L3 Switch Software", id + " uptime is 31 weeks, 4 days, 2 hours, 10 minutes"];
    if (/^sh(ow)? ip int/.test(l)) return brief;
    if (/^sh(ow)? int\S* st/.test(l)) return status;
    if (/^sh(ow)? vlan/.test(l)) return ["VLAN Name       Status    Ports", "1    default    active    Gi1/0/3", "10   servers    active    Gi1/0/2", "20   office     active    Gi1/0/4"];
    if (/^sh(ow)? mac/.test(l)) return ["Vlan    Mac Address       Type        Ports", "  10    0000.5e00.5301    DYNAMIC     Gi1/0/2", "  20    0000.5e00.5302    DYNAMIC     Gi1/0/4"];
    if (/^sh(ow)? (arp|ip arp)/.test(l)) return ["Protocol  Address      Age (min)  Hardware Addr   Type   Interface", "Internet  192.0.2.32          4   0000.5e00.5301  ARPA   Vlan10"];
    if (/^sh(ow)? /.test(l)) return [tr ? "% Örnek cihaz bu çıktıyı bilmiyor. Liste için: ?" : "% The sample device does not know this one. For a list: ?"];
    if (/^ping/.test(l)) return ["Sending 5, 100-byte ICMP Echos to " + (l.split(" ")[1] || "192.0.2.32") + ", timeout is 2 seconds:", "!!!!!", "Success rate is 100 percent (5/5), round-trip min/avg/max = 1/1/2 ms"];
    return ["% Invalid input detected.  (?)"];
  };
  return { get P() { return P(); }, run, hello: tr ? [D("Örnek cihaz, yanıtlar bu sayfadan."), D("Deneyin: show vlan brief   (liste: ?)")] : [D("Sample device, answered by this page."), D("Try: show vlan brief   (list: ?)")] };
};

const shellOf = id => LINUX[id] ? linux(id, LINUX[id]) : /^sw-/.test(id) ? cisco(id) : linux(id, { user: "admin", dir: "~", role: "ssh", files: {}, ls: [] });

// ---- a terminal that answers what is typed ----
const terms = new Map(); let n = 0;
const openTerm = a => {
  const id = a.target?.id ?? "host";
  if (DEAD.has(id)) return sleep(1700).then(() => { tell({ ev: "fail", id }); throw { code: "ssh", message: "connection timed out" }; });
  const sid = "t" + (++n), ch = a.onEvent.id, inside = a.docker, sh = inside ? inBox(inside) : shellOf(id);
  let i = 0, buf = "", hist = [], hi = 0, esc = "";
  const ev = m => window["_" + ch]?.({ index: i++, message: m }), out = s => ev({ type: "data", bytes: enc(s) });
  const exec = () => {
    const line = buf; buf = ""; out("\r\n");
    if (line.trim()) { hist.push(line); tell({ ev: "command", id, line: line.trim() }); } hi = hist.length;
    const c = line.trim();
    if (c === "clear" || c === "cls") return out("\x1b[2J\x1b[H" + sh.P);
    if (c === "exit" || c === "logout" || c === "quit") { out("logout\r\n"); terms.delete(sid); tell({ ev: "close", id, sid }); return ev({ type: "exit", code: 0 }); }
    const o = sh.run(line); out(o.map(x => x + "\r\n").join("") + sh.P);
  };
  const redraw = s => { out("\b \b".repeat([...buf].length) + s); buf = s; };
  const feed = data => { if (!sh.mute) for (const c of data) {
    if (esc) { esc += c; if (/[A-Za-z~]/.test(c)) { if (esc === "\x1b[A" && hi > 0) redraw(hist[--hi]); else if (esc === "\x1b[B") { hi = Math.min(hist.length, hi + 1); redraw(hist[hi] ?? ""); } esc = ""; } else if (esc.length === 2 && c !== "[" && c !== "O") esc = ""; continue; }
    if (c === "\x1b") { esc = c; continue; }
    if (c === "\r" || c === "\n") exec();
    else if (c === "\x7f" || c === "\b") { if (buf) { buf = [...buf].slice(0, -1).join(""); out("\b \b"); } }
    else if (c === "\x03") { buf = ""; out("^C\r\n" + sh.P); }
    else if (c === "\x0c") out("\x1b[2J\x1b[H" + sh.P + buf);
    else if (c >= " ") { buf += c; out(c); }
  } };
  terms.set(sid, { feed, id, up: false });
  (async () => { await sleep(350); out(sh.hello.map(x => x + "\r\n").join("") + sh.P); if (LINUX[id] && !inside) ev({ type: "sftpSupport", supported: true }); window.__done = true; const t = terms.get(sid); if (t) { t.up = true; tell({ ev: "open", id, sid, kind: "terminal" }); } })();
  return sid;
};

// ---- remote desktops: one picture each. The Windows desktop is drawn, the Linux one is a capture of a test machine. ----
const shows = new Map();
const openDisplay = a => {
  const id = a.target?.id ?? "", sid = "d" + (++n), ch = (a.onFrame || a.onEvent || a.channel).id;
  let i = 0; const s = m => window["_" + ch]?.({ index: i++, message: m });
  const f = (k, v, d) => { const u = new Uint8Array(1 + v.length * 2 + (d?.length || 0)); u[0] = k; const w = new DataView(u.buffer); v.forEach((x, j) => w.setUint16(1 + j * 2, x, true)); if (d) u.set(d, 1 + v.length * 2); return u.buffer; };
  shows.set(sid, id);
  setTimeout(async () => {
    try {
      const im = new Image(); im.src = /^desktop/.test(id) ? "demo/vnc.webp" : `demo/desk-${tr ? "tr" : "en"}.webp`; await im.decode();
      const c = document.createElement("canvas"); c.width = im.naturalWidth; c.height = im.naturalHeight; const g = c.getContext("2d"); g.drawImage(im, 0, 0);
      s(f(1, [c.width, c.height])); s(f(2, [0, 0, c.width, c.height], g.getImageData(0, 0, c.width, c.height).data));
    } catch (e) {}
    if (shows.has(sid)) tell({ ev: "open", id, sid, kind: "display" });
  }, 450);
  return { kind: "embedded", sessionId: sid };
};
const isOpen = id => [...terms.values()].some(t => t.id === id && t.up) || [...shows.values()].includes(id);

// ---- the shares of the two Windows servers, for the copy between them ----
// What files-01 keeps in D:\Muhasebe is what its remote desktop shows in the same folder. Folders made and files copied here stay until the page is reloaded.
const N = (a, b) => tr ? a : b, KB = 1024, MB = KB * KB, GB = MB * KB, day = (d, m = 12) => Date.UTC(2026, m - 1, d, 9, 30) / 1000;
const SYS = () => [["Program Files", 1, 0, day(3)], ["Users", 1, 0, day(9, 11)], ["Windows", 1, 0, day(12)]];
const F1 = "\\\\192.0.2.32", F2 = "\\\\192.0.2.41", ACC = F1 + "\\D$\\" + N("Muhasebe", "Accounting"), KEEP = F2 + "\\D$\\" + N("Yedek", "Backup");
const fs = new Map([
  [F1, [["C$", 1, 0, day(17)], ["D$", 1, 0, day(25)], ["Public", 1, 0, day(15)]]],
  [F1 + "\\C$", SYS()],
  [F1 + "\\D$", [[N("Muhasebe", "Accounting"), 1, 0, day(25)], [N("Yedekler", "Backups"), 1, 0, day(28)]]],
  [ACC, [[N("Arşiv", "Archive"), 1, 0, day(21)], [N("Şablonlar", "Templates"), 1, 0, day(2, 11)], [N("fatura-2026.xlsx", "invoices-2026.xlsx"), 0, 1.8 * MB, day(25)], [N("kurulum.iso", "setup.iso"), 0, 1.4 * GB, day(24)],
    [N("sozlesmeler.pdf", "contracts.pdf"), 0, 12 * MB, day(23)], [N("stok-listesi.xlsx", "stock-list.xlsx"), 0, 640 * KB, day(22)], [N("notlar.txt", "notes.txt"), 0, 3 * KB, day(18)]]],
  [ACC + "\\" + N("Arşiv", "Archive"), [[N("fatura-2025.xlsx", "invoices-2025.xlsx"), 0, 1.6 * MB, day(30, 1)], [N("stok-listesi-2025.xlsx", "stock-list-2025.xlsx"), 0, 610 * KB, day(30, 1)]]],
  [ACC + "\\" + N("Şablonlar", "Templates"), [[N("fatura-sablonu.xlsx", "invoice-template.xlsx"), 0, 48 * KB, day(2, 11)], [N("sozlesme-sablonu.docx", "contract-template.docx"), 0, 36 * KB, day(2, 11)]]],
  [F1 + "\\D$\\" + N("Yedekler", "Backups"), [["db-01-2026-12-27.bak", 0, 2.3 * GB, day(27)], ["db-01-2026-12-28.bak", 0, 2.3 * GB, day(28)]]],
  [F1 + "\\Public", [[N("duyuru.pdf", "notice.pdf"), 0, 240 * KB, day(15)], [N("telefon-listesi.xlsx", "phone-list.xlsx"), 0, 88 * KB, day(8)]]],
  [F2, [["C$", 1, 0, day(16)], ["D$", 1, 0, day(22)], ["NETLOGON", 1, 0, day(4, 9)]]],
  [F2 + "\\C$", SYS()],
  [F2 + "\\D$", [[N("Kurulum", "Deploy"), 1, 0, day(19)], [N("Yedek", "Backup"), 1, 0, day(22)]]],
  [F2 + "\\D$\\" + N("Kurulum", "Deploy"), [["readme.txt", 0, 2 * KB, day(19)], ["setup.msi", 0, 46 * MB, day(19)]]],
  [KEEP, [[N("stok-listesi-2025.xlsx", "stock-list-2025.xlsx"), 0, 610 * KB, day(30, 1)]]],
  [F2 + "\\NETLOGON", [["logon.cmd", 0, 1 * KB, day(4, 9)], ["printers.vbs", 0, 2 * KB, day(4, 9)]]],
]);
const PASS = Symbol(), clean = p => String(p).replace(/\\+$/, ""), ours = p => (p = clean(p), p.startsWith(F1) || p.startsWith(F2));
const cut = p => { p = clean(p); const k = p.lastIndexOf("\\"); return [p.slice(0, k), p.slice(k + 1)]; };
const gone = { code: "smb", message: N("Klasör bulunamadı.", "Folder not found.") };
// What a folder holds. A folder that is listed above but has no list of its own, such as Windows, is there and empty.
const dirAt = p => { if (!fs.has(p)) { const [up, name] = cut(p); if (!fs.get(up)?.some(e => e[0] === name && e[1])) return null; fs.set(p, []); } return fs.get(p); };
const smbList = async a => {
  if (!ours(a.path)) return old("smb_files_list", a);
  const at = clean(a.path), list = dirAt(at);
  if (!list) throw gone;
  return { path: at, parent: null, entries: list.map(([name, dir, size, when]) => ({ name, path: at + "\\" + name, is_dir: !!dir, is_symlink: false, size: Math.round(size || 0), modified_unix: when, permissions: null })) };
};
// A new folder on a sample share: true when it was made, false when it was there.
const smbFolder = async a => {
  if (!ours(a.path)) return PASS;
  const at = clean(a.path), [dir, name] = cut(at), up = dir === F1 || dir === F2 ? null : dirAt(dir);
  if (!up) throw gone;
  if (up.some(e => e[0].toLowerCase() === name.toLowerCase())) return false;
  up.push([name, 1, 0, Math.round(Date.now() / 1000)]); fs.set(at, []);
  return true;
};
// A copy moves at about what a gigabit link between two servers carries, so that the speed the app works out is a believable one.
const RATE = 96 * MB, TICK = 120, stopped = new Set();
const smbCopy = async a => {
  const [dir, base] = cut(a.source), item = dirAt(dir)?.find(e => e[0] === base && !e[1]), list = dirAt(clean(a.targetDir));
  if (!item || !list) throw gone;
  const total = Math.round(item[2] || 1);
  for (let sent = 0, i = 0; sent < total;) {
    await sleep(TICK); if (stopped.has(a.transferId)) throw { code: "cancelled", message: N("Kopya durduruldu.", "The copy was stopped.") };
    sent = Math.min(total, sent + RATE * TICK / 1000); window["_" + a.onProgress.id]?.({ index: i++, message: { transferred: Math.round(sent), total } }); }
  const was = list.findIndex(e => e[0].toLowerCase() === a.name.toLowerCase()), now = [a.name, 0, total, item[3]];
  if (was < 0) list.push(now); else list[was] = now;
  tell({ ev: "copied", name: a.name });
  return total;
};

// ---- services and logs of the Linux servers, services and events of the two Windows servers ----
// What is started or stopped here stays that way until the page is reloaded. One service of web-01 fails on purpose; a restart helps it.
const MIN = 60000, t0 = Date.now(), HOUR = 60 * MIN;
const stamp = ms => { const d = new Date(ms), p = x => String(x).padStart(2, "0"); return `${["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][d.getDay()]} ${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`; };
let pids = 900;
const unit = (name, title, o = {}) => { const s = { name, title, state: "running", start: "automatic", system: false, protected: false, user: "", file: `/usr/lib/systemd/system/${name.replace(/@.*/, "@")}.service`, memory: 24 * MB, failure: null, dependents: [], triggers: [], up: t0 - 221 * 24 * HOUR, ...o }; s.pid = s.state === "running" ? pids += 37 : 0; return s; };
const SYSTEM = [["cron", "Regular background program processing daemon"], ["dbus", "D-Bus System Message Bus"], ["polkit", "Authorization Manager"], ["rsyslog", "System Logging Service"], ["systemd-journald", "Journal Service"], ["systemd-logind", "User Login Management"], ["systemd-networkd", "Network Configuration"], ["systemd-resolved", "Network Name Resolution"], ["systemd-timesyncd", "Network Time Synchronization"], ["systemd-udevd", "Rule-based Manager for Device Events and Files"], ["unattended-upgrades", "Unattended Upgrades Shutdown"]];
const own = (name, title, o) => unit(name, title, { user: "deploy", file: `/etc/systemd/system/${name}.service`, ...o });
const exporter = () => unit("node-exporter", "Prometheus exporter for machine metrics", { user: "nobody", memory: 18 * MB });
const backup = () => own("backup-nightly", N("Gece yedeği", "Nightly backup"), { state: "stopped", start: "needed", user: "backup", triggers: ["backup-nightly.timer"] });
const UNITS = {
  "web-01": () => [unit("nginx", "A high performance web server and a reverse proxy server", { memory: 46 * MB }), own("shop-api", "Shop API", { memory: 212 * MB, up: t0 - 74 * HOUR }), own("shop-mailer", "Shop mail sender", { state: "restarting", failure: ["exit-code", 1], memory: null }), own("shop-worker", "Shop jobs", { memory: 148 * MB, up: t0 - 74 * HOUR }), unit("redis-server", "Advanced key-value store", { user: "redis", memory: 31 * MB }), exporter(), backup()],
  "web-02": () => [unit("nginx", "A high performance web server and a reverse proxy server", { memory: 41 * MB }), own("shop-api", "Shop API", { memory: 198 * MB, up: t0 - 74 * HOUR }), exporter()],
  "db-01": () => [unit("postgresql@17-main", "PostgreSQL Cluster 17-main", { user: "postgres", memory: 1.9 * GB }), exporter(), backup()],
  "app-01": () => [unit("containerd", "containerd container runtime", { memory: 64 * MB, dependents: ["docker"] }), unit("docker", "Docker Application Container Engine", { memory: 120 * MB, triggers: ["docker.socket"] }), exporter()],
};
const units = new Map(), unitsOf = id => { if (!units.has(id)) units.set(id, [...(UNITS[id] ?? (() => [exporter()]))(), ...SYSTEM.map(([n, t]) => unit(n, t, { system: true, memory: 9 * MB })), unit("ssh", "OpenBSD Secure Shell server", { system: true, protected: true, memory: 8 * MB })]); return units.get(id); };
// The journal: what each service wrote, and what systemd says about it.
const line = (ago, level, source, text, of) => ({ time: t0 - ago, level, source, text, of });
const RELAY = "192.0.2.25:587", SAYS = {
  nginx: ["information", "signal process started"], "shop-api": ["information", "listening on :8080"], "shop-worker": ["information", "job 1842 done in 198 ms"], "redis-server": ["information", "Ready to accept connections tcp"],
  "node-exporter": ["information", "Listening on address=127.0.0.1:9100"], "postgresql@17-main": ["information", "database system is ready to accept connections"], docker: ["information", "API listen on /run/docker.sock"], containerd: ["information", "containerd successfully booted in 0.041s"], "backup-nightly": ["information", "database dump: 214 MB, finished"] };
const journals = new Map(), journalOf = id => { if (!journals.has(id)) { const o = [line(52 * HOUR, "warning", "kernel", "TCP: request_sock_TCP: Possible SYN flooding on port 443. Sending cookies."), line(7 * HOUR, "information", "sshd", "Accepted publickey for " + (LINUX[id]?.user ?? "admin") + " from 192.0.2.50 port 50212 ssh2", "ssh")];
  for (const s of unitsOf(id)) { const say = SAYS[s.name]; if (s.name === "shop-mailer") for (let k = 18; k > 0; k--) o.push(line(k * 31000, "information", "systemd", "Started shop-mailer.service - Shop mail sender.", s.name), line(k * 31000 - 1100, "error", "shop-mailer", `cannot reach mail relay ${RELAY}: connection refused`, s.name), line(k * 31000 - 1200, "warning", "systemd", "shop-mailer.service: Main process exited, code=exited, status=1/FAILURE", s.name));
    else if (say) o.push(...[30, 20, 9, 3].map((h, i) => line(h * HOUR - i * 7 * MIN, say[0], s.name.replace(/@.*/, ""), say[1], s.name))); }
  if (id === "web-01") o.push(line(26 * HOUR, "warning", "nginx", "upstream server temporarily disabled while connecting to upstream: 127.0.0.1:8080", "nginx"));
  journals.set(id, o); } return journals.get(id); };
const LEVELS = ["critical", "error", "warning", "information"], atLeast = (level, least) => LEVELS.indexOf(level) <= LEVELS.indexOf(least);
const rooms = new Map();   // the window of the app and the server it looks at
const linuxList = id => unitsOf(id).map(({ up, ...s }) => ({ ...structuredClone(s), since: s.state === "running" ? stamp(up) : "", dependents: s.dependents.filter(d => unitsOf(id).find(x => x.name === d)?.state === "running") }));
const linuxAct = async a => { const id = rooms.get(a.id), all = unitsOf(id), s = all.find(x => x.name === a.name), log = journalOf(id); if (!s) throw gone;
  if (s.protected && a.action !== "start") throw { code: "svc_protected", message: "protected" };
  await sleep(900); let tick = 0; const now = Date.now(), say = (x, text, source = "systemd") => log.push({ time: now + tick++, level: "information", source, text, of: x.name });
  for (const x of [s, ...all.filter(d => s.dependents.includes(d.name) && d.state === "running")]) {
    if (a.action !== "start") say(x, `Stopped ${x.name}.service - ${x.title}.`);
    if (a.action === "stop") { Object.assign(x, { state: "stopped", pid: 0, memory: null, failure: null }); continue; }
    Object.assign(x, { state: "running", pid: pids += 37, memory: x.memory ?? 52 * MB, failure: null, up: now }); say(x, `Started ${x.name}.service - ${x.title}.`);
    if (x.name === "shop-mailer") for (const m of [`connected to mail relay ${RELAY}`, "queue: 14 messages waiting", "queue: 14 sent, 0 failed"]) say(x, m, x.name);
    else if (SAYS[x.name]) say(x, SAYS[x.name][1], x.name.replace(/@.*/, "")); }
  tell({ ev: "service", name: s.name, action: a.action }); return null; };
const journal = async a => { await sleep(220); const q = a.query, from = q.hours ? Date.now() - q.hours * HOUR : 0;
  return journalOf(rooms.get(a.id)).filter(e => (!q.service || e.of === q.service) && atLeast(e.level, q.least) && e.time >= from).sort((x, y) => x.time - y.time).slice(-q.count).map(({ of, ...e }) => e); };

// A Windows server names its own services; these two speak English.
const win = (name, title, o = {}) => ({ name, title, state: "running", pid: pids += 41, exit_code: 0, start: "automatic", triggered: false, system: true, account: "LocalSystem", program: "C:\\Windows\\system32\\svchost.exe -k netsvcs", description: "", needs: [], ...o });
const WINSYS = () => [win("Dnscache", "DNS Client", { account: "NetworkService" }), win("EventLog", "Windows Event Log", { account: "LocalService" }), win("LanmanServer", "Server", { description: "Supports file, print, and named-pipe sharing over the network." }), win("LanmanWorkstation", "Workstation", { account: "NetworkService", needs: ["Netlogon"] }), win("Spooler", "Print Spooler", { program: "C:\\Windows\\System32\\spoolsv.exe" }), win("TermService", "Remote Desktop Services", { start: "manual", account: "NetworkService" }), win("W32Time", "Windows Time", { start: "manual", triggered: true, account: "LocalService" }), win("WinDefend", "Microsoft Defender Antivirus Service"), win("wuauserv", "Windows Update", { state: "stopped", pid: 0, start: "manual", triggered: true })];
const app = (name, title, exe, o) => win(name, title, { system: false, program: `"C:\\Program Files\\${title}\\${exe}"`, ...o });
const WINS = { "files-01": () => [app("BackupAgent", "Backup Agent", "agent.exe", { state: "stopped", pid: 0, exit_code: 1053, start: "delayed", description: "Copies the shared folders to the backup server every night." }), app("InventoryAgent", "Inventory Agent", "inventory.exe"), app("ScanToFolder", "Scan to Folder", "scan.exe", { account: ".\\svc-scan" })],
  "dc-01": () => [app("InventoryAgent", "Inventory Agent", "inventory.exe"), win("NTDS", "Active Directory Domain Services", { needs: ["DNS", "Kdc"], program: "C:\\Windows\\System32\\lsass.exe" }), win("DNS", "DNS Server", { program: "C:\\Windows\\system32\\dns.exe" }), win("Kdc", "Kerberos Key Distribution Center", { program: "C:\\Windows\\System32\\lsass.exe" }), win("Netlogon", "Netlogon", { program: "C:\\Windows\\system32\\lsass.exe" })] };
const wins = new Map(), winOf = id => { if (!wins.has(id)) wins.set(id, [...(WINS[id] ?? (() => []))(), ...WINSYS()]); return wins.get(id); };
const happened = (ago, log, level, source, id, text) => ({ at: t0 - ago, log, level, source, id, text });
const events = new Map(), eventsOf = id => { if (!events.has(id)) events.set(id, [
  ...(id === "files-01" ? [happened(6 * HOUR, "system", "error", "Service Control Manager", 7000, "The Backup Agent service failed to start due to the following error:\nThe service did not respond to the start or control request in a timely fashion."), happened(6 * HOUR + 30000, "system", "error", "Service Control Manager", 7009, "A timeout was reached (30000 milliseconds) while waiting for the Backup Agent service to connect."), happened(6.1 * HOUR, "application", "error", "Backup Agent", 100, "Backup Agent cannot open D:\\Backups\\catalog.db: the file is in use."), happened(31 * HOUR, "application", "information", "Backup Agent", 10, "Backup Agent finished: 2 folders, 2.3 GB.")]
    : [happened(44 * HOUR, "system", "warning", "Microsoft-Windows-DNS-Client", 1014, "Name resolution for the name update.example.com timed out after none of the configured DNS servers responded.")]),
  happened(20 * HOUR, "system", "warning", "Microsoft-Windows-Time-Service", 36, "The time service has not synchronized the system time for 86400 seconds because none of the time service providers provided a usable time stamp."), happened(9 * HOUR, "system", "information", "Microsoft-Windows-Kernel-General", 16, "The access history in hive was cleared updating 812 keys and creating 64 modified pages."), happened(12 * HOUR, "application", "information", "Inventory Agent", 1, "Inventory Agent: report sent.")]); return events.get(id); };
const asked = new Map();   // the events of the last question of a window, for their texts
const winEvents = async a => { await sleep(260); const q = a.query, from = q.hours ? Date.now() - q.hours * HOUR : 0, l = eventsOf(rooms.get(a.id)).filter(e => e.log === q.log && atLeast(e.level, q.least) && e.at >= from).sort((x, y) => y.at - x.at); asked.set(a.id, l);
  return { events: l.map(e => ({ time: new Date(e.at).toISOString(), level: e.level, source: e.source, id: e.id })), more: false, oldWay: false }; };
const runningBelow = (id, s) => winOf(id).filter(x => s.needs.includes(x.name) && x.state === "running");
const winAct = async a => { const id = rooms.get(a.id), s = winOf(id).find(x => x.name === a.name); if (!s) throw { code: "win_gone", message: "" };
  await sleep(1000); for (const x of [s, ...(a.action === "start" ? [] : runningBelow(id, s))]) { const on = a.action !== "stop"; Object.assign(x, { state: on ? "running" : "stopped", pid: on ? pids += 41 : 0, exit_code: 0 });
    eventsOf(id).push({ at: Date.now(), log: "system", level: "information", source: "Service Control Manager", id: 7036, text: `The ${x.title} service entered the ${on ? "running" : "stopped"} state.` }); }
  tell({ ev: "service", name: s.name, action: a.action }); return []; };
// The app asks before it stops something, in a window of the operating system. In a browser that is the browser's own question.
// Where a page may not ask, as inside some previews, the answer comes back at once; there the sample goes on without it.
const question = a => { if (!document.querySelector("[data-services]")) return PASS; const [yes, no] = a.buttons?.OkCancelCustom ?? ["Ok", "Cancel"], at = performance.now(), ok = window.confirm(a.message); return ok || performance.now() - at < 25 ? yes : no; };

let dock = null;   // the host the Docker window looks at
const X = {
  terminal_open: openTerm,
  terminal_write: a => { terms.get(a.sessionId)?.feed(a.data); return null; },
  display_open: openDisplay,
  session_close: a => { const t = terms.get(a.sessionId), d = shows.get(a.sessionId); terms.delete(a.sessionId); shows.delete(a.sessionId); if (t || d) tell({ ev: "close", id: t ? t.id : d, sid: a.sessionId }); return null; },
  smb_files_list: smbList,
  smb_files_copy: smbCopy,
  local_ensure_dir: smbFolder,
  docker_open: async a => { await sleep(500); if (DEAD.has(a.target?.id)) throw { code: "ssh", message: "connection timed out" }; dock = a.target?.id; tell({ ev: "tool", name: "docker" }); return null; },
  docker_list: async () => { await sleep(200); if (!LINUX[dock]?.boxes) throw { code: "docker_missing", message: "docker: command not found" }; return structuredClone(BOXES); },
  docker_prepare: a => ({ ticket: null, container: a.container, shell: a.shell ? "bash" : null, sudo: false }),
  docker_close: () => null,
  app_in_use: () => null,
  linux_services_open: async a => { const id = a.target?.id; if (DEAD.has(id)) { await sleep(1700); throw { code: "ssh", message: "connection timed out" }; } await sleep(500); rooms.set(a.id, id); tell({ ev: "tool", name: "services" }); return null; },
  linux_services_close: a => { rooms.delete(a.id); return null; },
  linux_services: async a => { await sleep(200); return linuxList(rooms.get(a.id)); },
  linux_services_sudo: () => null,
  linux_service_act: linuxAct,
  linux_journal: journal,
  windows_server_open: async a => { await sleep(500); rooms.set(a.id, a.nodeId ?? a.target?.id); return { smb: true, rpc: true }; },
  windows_server_close: a => { rooms.delete(a.id); asked.delete(a.id); return null; },
  windows_services: async a => { await sleep(260); return winOf(rooms.get(a.id)).map(({ name, title, state, pid, exit_code }) => ({ name, title, state, pid, exit_code })); },
  windows_service_starts: a => a.names.map(n => winOf(rooms.get(a.id)).find(s => s.name === n)).filter(Boolean).map(({ name, start, triggered, system }) => ({ name, start, triggered, system })),
  windows_service_detail: async a => { await sleep(150); const id = rooms.get(a.id), s = winOf(id).find(x => x.name === a.name); return { account: s.account, program: s.program, description: s.description, dependents: runningBelow(id, s).map(({ name, title }) => ({ name, title })) }; },
  windows_service_act: winAct,
  windows_events: winEvents,
  windows_event_texts: a => (asked.get(a.id) ?? []).slice(a.from, a.from + a.count).map(e => e.text),
  "plugin:dialog|message": question,
  network_way: () => ({ kind: "wired", name: "Ethernet", description: "Gigabit Ethernet", address: "192.0.2.50" }),
  sftp_terminal_dir: a => { const h = LINUX[terms.get(a.sessionId)?.id]; return h ? "/home/" + h.user + h.dir.slice(1) : null; },
  sftp_speed_limit: () => null,
  sftp_cancel: a => { stopped.add(a.transferId); return PASS; },
};
// What the sample servers cannot do. Calls that only tidy up answer nothing; anything that would
// save, change or reach a real machine is refused in the app's own way, with a sentence that says why.
const QUIET = /^(plugin:|tab_window_|web_embed_|terminal_(resize|hold|set_log|answer|send_password)$|display_(input|cancel_transfer|fetch_files)$|(last_session|tree)_set|log_frontend_error$|update_dismiss$|smb_files_close$|capture_clear$|new_keys_answer$|serial_break$|link_open$|\w+_(stop|cancel)$)/;
const KNOWN = new Set("scan_plan ip_scan virtual_logins virtual_fetch smb_files_open local_stat vault_status tree_load recent_list recent_record app_info get_settings update_settings last_session_get snippet_list command_list device_logins_list defaults_get auto_backup_status domain_credentials_list team_state tool_list workspace_list smart_folder_list self_update_cleanup probe_nodes_batch probe_endpoint check_for_updates node_get sftp_open sftp_realpath sftp_list sftp_read_text_file bulk_run_plan config_backup_list config_backup_diff config_daily_get config_daily_seen device_kinds".split(" "));
const EMPTY = { beta_notice: null, tunnel_list: [], deleted_list: [], serial_ports: [], ssh_agent_keys: [], template_list: [], inventory_list: [], device_check_list: [], net_read_commands: [], defaults_login_carriers: [], team_history: [], log_tail: "", reveal_node_password: null, copy_node_password: null, hello_support: { available: false, reason: null } };
const NO = { code: "demo", message: tr ? "Tarayıcı denemesinde bu yok. Örnek sunucular değiştirilemez, gerçek bir bağlantı da kurulmaz; uygulamayı indirince çalışır." : "Not in the browser trial. The sample servers cannot be changed and nothing really connects; it works once you install the app." };
const FONT = "Cascadia Mono, Consolas, 'DejaVu Sans Mono', Menlo, monospace";   // the app's own default, then what other systems have
let saved = null, base = null;
window.__calls = []; window.__refused = new Set();
T.invoke = async (c, a) => {
  if (window.__calls.length < 600) window.__calls.push(c);
  if (X[c]) { const r = await X[c](a); if (r !== PASS) return r; }
  if (c in EMPTY) return structuredClone(EMPTY[c]);
  if (!KNOWN.has(c) && !QUIET.test(c)) { window.__refused.add(c); tell({ ev: "refused", c }); throw NO; }
  if (c === "get_settings" && saved) return structuredClone(saved);
  const r = await old(c, a);
  // Web tabs need the desktop app; the trial leaves those two hosts out.
  if (c === "tree_load" && r) { const gone = new Set(r.nodes.filter(x => x.protocol === "web").map(x => x.id)); r.nodes = r.nodes.filter(x => !gone.has(x.id)); for (const x of r.nodes) x.children = x.children.filter(k => !gone.has(k)); r.roots = r.roots.filter(k => !gone.has(k)); }
  if (c === "get_settings" && r) { r.general.look = window.__look || r.general.look; r.general.startup_animation = !matchMedia("(prefers-reduced-motion: reduce)").matches; r.terminal.font_family = FONT; if (r.security) { r.security.auto_lock_minutes = 1440; r.security.modern_ssh_only ??= false; }   /* set, so the app does not offer it; long, so the trial does not lock */ base ??= { look: r.general.look, theme: r.general.theme }; }
  // As a new vault is: host names encrypted too, so the app does not offer it.
  if (c === "vault_status" && r) r.hostsEncrypted = true;
  // A site carries no version number, so the trial shows none either.
  if (c === "app_info" && r) r.version = "";
  if (c === "update_settings" && r) { const was = saved?.general ?? base ?? {}; saved = structuredClone(r); if (r.general.look !== was.look || r.general.theme !== was.theme) tell({ ev: "look", look: r.general.look }); }
  if (c === "sftp_open") tell({ ev: "files" });
  if (c === "ip_scan") tell({ ev: "tool", name: "scan" });
  if (c === "config_backup_diff") tell({ ev: "tool", name: "diff" });
  return r;
};

// ---- the page around the trial can open a host, press a shortcut or open a tool ----
const row = id => document.querySelector(`[data-tree-id="${CSS.escape(id)}"]`);
const press = (k, el) => (el || document.activeElement || document.body).dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...k }));
const setVal = (el, v) => { Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value").set.call(el, v); el.dispatchEvent(new Event(el.tagName === "SELECT" ? "change" : "input", { bubbles: true })); };
const palIn = () => [...document.querySelectorAll("input")].find(x => x.placeholder.startsWith(L.pal));
const over = () => document.querySelector('[role="dialog"], [aria-modal="true"]') || palIn();
const calm = async () => { for (let k = 0; k < 4 && over(); k++) { const o = over(); press({ key: "Escape", code: "Escape" }, o.matches("input") ? o : o.querySelector("input,button") || document.body); await sleep(160); } };
const dbl = id => { const r = row(id); if (!r) return false; r.scrollIntoView?.({ block: "nearest" }); r.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true, view: window })); return true; };
let mute = 0;
const palette = async q => { await calm(); mute = Date.now() + 2500; press({ key: "k", code: "KeyK", ctrlKey: true }, document.body); const i = await until(palIn, 3000); if (!i) return false; setVal(i, q); await sleep(260); press({ key: "Enter", code: "Enter" }, i); await sleep(300); return true; };
// A host is opened from the list. The list draws only the rows near what it shows, so a row can be missing, above all
// while the list is closed; then the host is opened through the search box. That also opens the list, so one that was closed is closed again.
const shut = () => !!document.querySelector("aside")?.classList.contains("hidden");
const go = async id => { if (dbl(id)) return; const was = shut(); await palette(id);
  if (was && await until(() => !shut(), 700)) document.querySelector(`button[aria-label="${L.hide}"]`)?.click(); };
const host = async id => { await calm(); await go(id); await until(() => isOpen(id), 4000); await sleep(350); };
const button = text => [...document.querySelectorAll("button")].filter(b => b.textContent.trim() === text && !b.disabled).pop();
let busy = false;
const TOOLS = {
  // The command vault beside a switch's terminal, on the ready-made commands.
  commands: async () => { await host("sw-core-01"); if (!document.querySelector("[data-command-tabs]")) press({ key: "K", code: "KeyK", ctrlKey: true, shiftKey: true }, document.body); const tabs = await until(() => document.querySelector("[data-command-tabs]")); tabs?.querySelectorAll("button")[1]?.click(); },
  // Yesterday's and today's backup of a switch, side by side.
  diff: async () => { await palette(L.config); (await until(() => button(L.diff)))?.click(); },
  // A scan of the sample network.
  scan: async () => { await palette(L.scan); const i = await until(() => document.querySelector('input[data-scan="range"]')); if (!i) return; setVal(i, "192.0.2.x"); (await until(() => { const b = i.form?.querySelector('button[type="submit"]'); return b && !b.disabled && b; }, 3000))?.click(); },
  // The containers of a server.
  docker: async () => { await host("app-01"); await palette("Docker: app-01"); await until(() => document.querySelector("[data-container]")); },
  // The services of a Linux server, one of them failing.
  services: async () => { await host("web-01"); await palette(L.services + "web-01"); await until(() => document.querySelector("[data-linux-services] [data-service]")); },
  // Two Windows servers side by side, each in a folder: a file can be picked and sent at once.
  smbcopy: async () => { await host("files-01"); await host("dc-01"); await palette(L.smb);
    for (const [side, name, path] of [["left", "files-01", ACC], ["right", "dc-01", KEEP]]) {
      const pick = () => document.querySelector(`select[data-smb-host="${side}"]`), root = path.slice(0, path.indexOf("\\", 2));
      const s = await until(() => { const e = pick(); return e && [...e.options].some(o => o.text.includes(name)) && e; }); if (!s) return;
      const want = [...s.options].find(o => o.text.includes(name)).value; if (s.value !== want) setVal(s, want);
      // The address box of that side, once it shows this server.
      const box = await until(() => { for (let p = pick()?.parentElement; p; p = p.parentElement) { const i = p.querySelector("form input"); if (i) return i.value.startsWith(root) && i; } }, 4000); if (!box) continue;
      if (box.value !== path) { setVal(box, path); await sleep(80); box.form.requestSubmit(); await sleep(350); } } },
};
addEventListener("message", async e => { const m = e.data; if (!m || !m.rr) return;
  if (m.do === "open") await go(m.id);
  if (m.do === "key") press({ key: m.key, code: m.code, ctrlKey: !!m.ctrl, shiftKey: !!m.shift });
  if (m.do === "type") { const t = await until(() => [...terms.values()].filter(x => x.up && (!m.id || x.id === m.id)).pop(), 4000); if (t) { let k = 0; const go = () => { t.feed(m.text[k++]); if (k < m.text.length) setTimeout(go, 55); }; go(); } }
  if (m.do === "files") { await host("web-01"); press({ key: "S", code: "KeyS", ctrlKey: true, shiftKey: true }, document.body); }
  if (m.do === "look") { await calm(); document.querySelector(`button[aria-label="${L.look}"]`)?.click(); }
  if (m.do === "tool" && TOOLS[m.name] && !busy) { busy = true; try { await TOOLS[m.name](); } finally { busy = false; tell({ ev: "shown", name: m.name }); } }
  if (m.do === "focus") window.focus();
});
// The search box counts however it was opened: the shortcut, the magnifier or the start page.
let pal = false; setInterval(() => { const on = !!palIn(); if (on && !pal && Date.now() > mute) tell({ ev: "search" }); pal = on; }, 250);
const ready = setInterval(() => { if (document.querySelector("[data-tree-id]")) { clearInterval(ready); tell({ ev: "ready" }); } }, 150);
})();
