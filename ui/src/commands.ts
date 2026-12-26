// Command vault logic: parameters, dangerous commands, device types.
// Plain logic, also run by `npm --prefix ui test`.
import type { CommandLibrary, SavedCommand } from "./api";
import { fold } from "./search.ts";

/** Details of the connection that fill parameters of the same meaning. */
export interface CommandHost {
  host: string;
  user: string;
  port: string;
}

export interface CommandParam {
  name: string;
  /** Text after `=`; null = has to be filled in. */
  fallback: string | null;
  /** Filled from the active connection. */
  from: keyof CommandHost | null;
  /** The name says that it is a secret: typed hidden, never remembered. */
  secret: boolean;
}

// `{{name}}` or `{{name=default}}`. `{{.Names}}` and `{{json .}}` belong to Docker.
const PARAM = /\{\{[ \t]*([\p{L}_][\p{L}\p{N}_-]*)[ \t]*(?:=([^{}\n]*))?\}\}/gu;
/** Words of the Go templates that Docker and others take in `--format`. */
const TEMPLATE_WORDS = ["end", "else", "break", "continue"];

const FROM_HOST: Record<string, keyof CommandHost> = {
  host: "host",
  ip: "host",
  user: "user",
  username: "user",
  kullanici: "user",
  benutzer: "user",
  usuario: "user",
  utilisateur: "user",
  port: "port",
};
const SECRET = /(^|[_-])(parola|sifre|password|passwd|pass|pwd|passwort|kennwort|contrasena|clave|motdepasse|mdp|senha|secret|token|otp|pin)([_-]|\d*$)/;

/** Two spellings of one parameter (`Host`, `host`) are the same field. */
const keyOf = (name: string) => fold(name);
const isParam = (name: string, fallback: string | undefined) => fallback !== undefined || !TEMPLATE_WORDS.includes(name);

/** Parameters of a command in the order of their first use. */
export function commandParams(command: string): CommandParam[] {
  const found = new Map<string, CommandParam>();
  for (const [, name, fallback] of command.matchAll(PARAM)) {
    if (!isParam(name, fallback)) continue;
    const key = keyOf(name);
    const known = found.get(key);
    if (known) known.fallback ??= fallback?.trim() ?? null;
    else found.set(key, { name, fallback: fallback?.trim() ?? null, from: FROM_HOST[key] ?? null, secret: SECRET.test(key) });
  }
  return [...found.values()];
}

/** What a parameter starts with: the connection first, then its default. */
export function startValue(param: CommandParam, host: CommandHost | null): string {
  return (param.from && host?.[param.from]) || param.fallback || "";
}

/** Characters that end a line or do not show in the terminal. */
const CONTROL = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g;

/** Values by parameter name. */
export type CommandValues = Record<string, string>;

/** Parameters that still need a value. */
export function missingParams(command: string, values: CommandValues): string[] {
  return commandParams(command)
    .filter((p) => p.fallback === null && !values[p.name]?.replace(CONTROL, "").trim())
    .map((p) => p.name);
}

/**
 * The text for the terminal. `show` is for the preview: it hides secrets and
 * leaves what is not filled in yet as it is. A value cannot add a line.
 */
export function fillCommand(command: string, values: CommandValues, show = false): string {
  const params = new Map(commandParams(command).map((p) => [keyOf(p.name), p]));
  return command.replace(PARAM, (whole, name: string, fallback: string | undefined) => {
    const param = isParam(name, fallback) ? params.get(keyOf(name)) : undefined;
    if (!param) return whole;
    const value = (values[param.name] ?? "").replace(CONTROL, "") || param.fallback || "";
    if (!show) return value;
    if (!value) return param.fallback === null ? whole : "";
    return param.secret ? "\u2022\u2022\u2022\u2022" : value;
  });
}

/**
 * The command as it can be pasted somewhere else. Null while a value is missing;
 * a command with a secret is never copied.
 */
export function copyText(command: string, host: CommandHost | null, typed: CommandValues = {}): string | null {
  const params = commandParams(command);
  if (params.some((p) => p.secret)) return null;
  const values = Object.fromEntries(params.map((p) => [p.name, typed[p.name] ?? startValue(p, host)]));
  return missingParams(command, values).length > 0 ? null : fillCommand(command, values);
}

/** What a list shows of a command: without the start that all PowerShell commands share. */
export const listText = (command: string): string => /^powershell -NoProfile -Command "([^"]*)"$/.exec(command)?.[1] ?? command;

/** A value with characters that mean something to a shell. */
export function hasShellCharacters(values: CommandValues): boolean {
  return Object.values(values).some((v) => /[;&|`$<>(){}\\'"\n]/.test(v));
}

/**
 * Commands known to delete, stop or restart something, on Linux, Docker, Proxmox,
 * Ceph, ESXi, Nutanix, PostgreSQL and network devices. A hint, not a guarantee.
 */
const RISKY: RegExp[] = [
  // Linux
  /(?<![\w-])rm\s+\S+/,
  /\b(mkfs(\.\w+)?|wipefs|fdisk|sfdisk|sgdisk|parted|shred|blkdiscard|vgremove|lvremove|pvremove|swapoff|umount)\b/,
  /\bdd\b[^\n]*\bof=/,
  /\b(shutdown|poweroff|halt|reboot|telinit)\b/,
  /\binit\s+[06]\b/,
  /\bsystemctl\s+(-\S+\s+)*(stop|restart|try-restart|reload-or-restart|disable|mask|kill|isolate|reboot|poweroff)\b/,
  /\bservice\s+\S+\s+(stop|restart)\b/,
  /\b(kill|killall|pkill)\s/,
  /\b(chmod|chown|chgrp)\s+(-\S+\s+)*-(\w*R\w*|-recursive)\b/,
  /\b(iptables|ip6tables)\s+(-\S+\s+\S+\s+)*(-F|-X|-P|--flush)\b/,
  /\b(nft\s+(flush|delete)|ufw\s+(disable|reset|delete)|ip\s+link\s+set\s+[^\n]*\bdown|ifdown|crontab\s+-r|userdel|groupdel|truncate)\b/,
  /\bfind\b[^\n]*\s-(delete|exec\s+rm)\b/,
  /\b(apt|apt-get|dnf|yum)\s+(-\S+\s+)*(remove|purge|autoremove|upgrade|dist-upgrade|full-upgrade)\b/,
  /\b(curl|wget)\b[^\n]*\|\s*(sudo\s+)?(ba|z|da)?sh\b/,
  /:\(\)\s*\{/,
  />\s*\/dev\/(sd|nvme|vd|hd|mapper)/,
  // Docker
  /\bdocker\s+(-\S+\s+)*((container|image|volume|network|system|builder)\s+)?(rm|rmi|stop|restart|kill|prune|remove|pause)\b/,
  /\bdocker(\s+|-)compose\b[^\n]*\s(down|stop|restart|rm|kill)\b/,
  // Proxmox, Ceph, ZFS
  /\b(qm|pct)\s+(destroy|stop|shutdown|reset|reboot|rollback|migrate|suspend|delsnapshot)\b/,
  /\b(pvecm\s+(delnode|expected)|ha-manager\s+(remove|migrate|relocate)|pvesm\s+(remove|free))\b/,
  /\bceph\s+osd\s+(out|down|rm|purge|destroy|crush\s+(rm|remove)|pool\s+(delete|rm)|set)\b/,
  /\b(zpool|zfs)\s+(destroy|offline|detach|export|rollback|labelclear)\b/,
  // ESXi, Nutanix
  /\bvim-cmd\s+(vmsvc\/(power\.(off|reset|reboot|shutdown|suspend)|destroy|unregister|snapshot\.(remove|revert))|hostsvc\/maintenance_mode_enter)/,
  /\besxcli\b[^\n]*\s(remove|delete|kill|poweroff|reboot|unmount|uninstall)\b/,
  /\besxcli\b[^\n]*\bmaintenanceMode\s+set\b/,
  /\b(acli\s+(\S*\.)?(vm\.)?(off|delete|force_off|reset)\b|acli\s+vm\.(off|shutdown|delete|force_off|reset|power_cycle)|acli\s+host\.enter_maintenance_mode|cluster\s+(stop|destroy)|cvm_shutdown|genesis\s+(stop|restart))\b/,
  // SQL
  /\b(drop\s+(database|table|schema|index|role|user|view)|truncate\s+table|delete\s+from|update\s+\S+\s+set|alter\s+(table|system|role|database)|pg_terminate_backend|pg_cancel_backend|dropdb|dropuser|pg_dropcluster|pg_ctlcluster\s+\S+\s+\S+\s+(stop|restart))\b/i,
  // Huawei, Cisco, Juniper, FortiGate, Palo Alto
  /^\s*(system-view|configure|conf(igure)?\s+t(erminal)?|edit\s+(exclusive|private)|config\s+\S+)\b/im,
  // `no page` and `no paging` only show the output in one piece.
  /^\s*(undo|reload|restart|reset|erase|format|no(?!\s+pag(e|ing)\s*$)|clear)\s+\S/im,
  /^\s*(reload|commit|write\s+(erase|memory)|copy\s+\S+\s+(startup-config|running-config))\b/im,
  /^\s*(delete|set\s+deviceconfig|set\s+(interfaces|protocols|routing-options|security|system|vlans|network|rulebase|policies))\b/im,
  /\brequest\s+(system\s+(reboot|halt|power-off|zeroize|software|private-data-reset)|restart|shutdown|high-availability\s+state\s+suspend)\b/i,
  /\bexecute\s+(reboot|shutdown|factoryreset\w*|formatlogdisk|erase-disk|restore|ha\s+(failover|disconnect))\b/i,
  // MikroTik, Check Point, pfSense
  /^\s*\/[a-z][^\n]*[\s/](remove|disable|reset|reset-\w+|reboot|shutdown)\b/im,
  /\b(cpstop|cprestart|fw\s+unloadlocal|clusterXL_admin\s+down|pfctl\s+(-\S+\s+)*-(d|F))\b/,
  // Windows, Kubernetes
  /(?<![-\w])(restart|stop|remove|clear|disable|uninstall|format|reset)-(computer|service|process|item|itemproperty|content|eventlog|volume|disk|partition|vm|netadapter|netipaddress|netroute|windowsfeature|localuser|ad\w+|cluster\w*|website|webapppool|smbshare|scheduledtask)\b/i,
  /\bkubectl\b[^\n|]*\s(delete|drain|cordon|scale|replace|patch|taint|rollout\s+(restart|undo))\b/,
  /\bhelm\s+(-\S+\s+)*(uninstall|delete|rollback)\b/,
  // Server hardware
  /\bracadm\b[^\n]*\s(serveraction\s+(powerdown|powercycle|hardreset|graceshutdown)|racreset\w*|clrsel|systemerase|storage\s+(deletevd|init|resetconfig))\b/i,
  /\bipmitool\b[^\n]*\s(power\s+(off|cycle|reset|soft)|sel\s+clear|[mb]mc\s+reset|mc\s+reset)\b/,
  /\b(nvme\s+(format|sanitize)|mdadm\b[^\n]*\s--(stop|fail|remove|zero-superblock))\b/,
  // Redis, MongoDB, MySQL
  /\bredis-cli\b[^\n]*\s(flushall|flushdb|del|unlink|replicaof|slaveof|config\s+set)\b/i,
  /\.\s*(drop|dropDatabase|dropUser|deleteOne|deleteMany|updateMany|shutdownServer|stepDown)\s*\(/,
  /\b((stop|reset)\s+(slave|replica|master)|purge\s+binary\s+logs)\b/i,
  /\bdiag(nose)?\s+(sys\s+(kill|session\s+clear|ha\s+reset-uptime)|vpn\s+ike\s+gateway\s+clear)\b/i,
];

/** The part of the text that is known to be dangerous, or null. */
export function riskyPart(text: string): string | null {
  // A second look without quotes and backslashes finds r"m" and \rm.
  const plain = text.replace(/\\\n/g, " ").replace(/["'\\]/g, "");
  let first: { at: number; part: string } | null = null;
  for (const source of [text, plain]) {
    for (const pattern of RISKY) {
      const m = pattern.exec(source);
      if (m && (!first || m.index < first.at)) first = { at: m.index, part: m[0].trim() };
    }
    if (first) return first.part;
  }
  return null;
}

/** A device type with ready-made commands, and the words that give it away. */
export interface DeviceKind {
  id: string;
  title: string;
  /** Models or systems it is for; the same in every language. */
  models?: string;
  category: "network" | "system" | "database";
  /** In the name or folder of a host, or in how its SSH server names itself. */
  words: string[];
  /** Its ready-made commands are hidden until the user switches them on. */
  off?: boolean;
}

export const DEVICE_KINDS: DeviceKind[] = [
  { id: "huawei", title: "Huawei", models: "VRP, S, CloudEngine", category: "network", words: ["huawei", "vrp", "cloudengine"] },
  { id: "juniper", title: "Juniper", models: "Junos: EX, QFX, SRX, MX", category: "network", words: ["juniper", "junos", "srx"] },
  { id: "cisco", title: "Cisco", models: "IOS, IOS XE: Catalyst", category: "network", words: ["cisco", "nexus", "catalyst"] },
  { id: "fortigate", title: "FortiGate", models: "FortiOS", category: "network", words: ["fortigate", "fortinet", "forti", "fgt", "fortios"] },
  { id: "paloalto", title: "Palo Alto", models: "PAN-OS", category: "network", words: ["paloalto", "palo", "panos"] },
  { id: "nexus", title: "Cisco Nexus", models: "NX-OS: 3000, 5000, 7000, 9000", category: "network", words: ["nexus", "nxos", "n9k", "n7k", "n5k", "n3k"], off: true },
  { id: "asa", title: "Cisco ASA", models: "ASA, Firepower", category: "network", words: ["asa", "firepower", "ftd"], off: true },
  { id: "arubacx", title: "Aruba CX", models: "AOS-CX: 6000, 6100, 6200, 6300, 6400, 8000", category: "network", words: ["arubacx", "aoscx", "aos-cx", "aruba-cx", "aruba"], off: true },
  { id: "procurve", title: "HPE / Aruba ProCurve", models: "2530, 2540, 2920, 2930, 3810, 5400R", category: "network", words: ["procurve", "provision", "aruba", "mocana"], off: true },
  { id: "arubawlan", title: "Aruba Wi-Fi", models: "ArubaOS controller", category: "network", words: ["arubaos", "aruba"], off: true },
  { id: "comware", title: "HPE / H3C Comware", models: "5130, 5140, 5500, 5900", category: "network", words: ["comware", "h3c", "flexfabric"], off: true },
  { id: "arista", title: "Arista", models: "EOS", category: "network", words: ["arista", "eos", "veos"], off: true },
  { id: "dellos", title: "Dell OS10", models: "PowerSwitch", category: "network", words: ["dellos", "os10", "powerswitch", "force10"], off: true },
  { id: "extreme", title: "Extreme", models: "EXOS, Switch Engine", category: "network", words: ["extreme", "exos"], off: true },
  { id: "ruckus", title: "Ruckus / Brocade ICX", models: "FastIron: ICX 7150, 7250, 7450", category: "network", words: ["ruckus", "icx", "brocade", "fastiron"], off: true },
  { id: "alcatel", title: "Alcatel-Lucent OmniSwitch", models: "AOS 8: 6360, 6560, 6860, 6900", category: "network", words: ["alcatel", "omniswitch"], off: true },
  { id: "mikrotik", title: "MikroTik", models: "RouterOS", category: "network", words: ["mikrotik", "routeros", "routerboard", "rosssh"], off: true },
  { id: "checkpoint", title: "Check Point", models: "Gaia", category: "network", words: ["checkpoint", "check-point", "gaia"], off: true },
  { id: "pfsense", title: "pfSense / OPNsense", category: "network", words: ["pfsense", "opnsense"], off: true },
  { id: "proxmox", title: "Proxmox / Ceph", category: "system", words: ["proxmox", "pve", "ceph", "pbs"] },
  { id: "docker", title: "Docker", category: "system", words: ["docker", "container", "konteyner"] },
  { id: "kubernetes", title: "Kubernetes", category: "system", words: ["kubernetes", "k8s", "k3s", "rke", "kube"], off: true },
  { id: "linux", title: "Ubuntu / Debian", category: "system", words: ["ubuntu", "debian", "linux"] },
  { id: "rhel", title: "Red Hat / Rocky / Alma", category: "system", words: ["rhel", "redhat", "rocky", "alma", "almalinux", "centos", "fedora"], off: true },
  { id: "windows", title: "Windows Server", models: "2016, 2019, 2022, 2025; Windows 10, 11", category: "system", words: ["windows", "winsrv", "win"] },
  { id: "esxi", title: "VMware ESXi", category: "system", words: ["esxi", "esx", "vmware"] },
  { id: "nutanix", title: "Nutanix", category: "system", words: ["nutanix", "ahv", "cvm", "ntnx"] },
  { id: "hardware", title: "IPMI / SMART (Linux)", category: "system", words: ["hardware", "donanim", "ipmi"] },
  { id: "idrac", title: "Dell iDRAC", category: "system", words: ["idrac", "drac", "poweredge"] },
  { id: "postgres", title: "PostgreSQL", category: "database", words: ["postgres", "postgresql", "pgsql", "pg", "db", "database", "veritabani"] },
  { id: "mysql", title: "MySQL / MariaDB", category: "database", words: ["mysql", "mariadb", "galera"], off: true },
  { id: "mssql", title: "Microsoft SQL Server", category: "database", words: ["mssql", "sqlserver", "sql"], off: true },
  { id: "redis", title: "Redis", category: "database", words: ["redis", "valkey"], off: true },
  { id: "mongodb", title: "MongoDB", category: "database", words: ["mongodb", "mongo"], off: true },
];

const tokens = (text: string) => fold(text).split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** Words that tie a group to hosts, unless the user chose others for it. */
export function defaultWords(group: string): string[] {
  const exact = DEVICE_KINDS.find((k) => fold(k.title) === fold(group.trim()));
  if (exact) return [...exact.words];
  const own = tokens(group);
  const kinds = DEVICE_KINDS.filter((k) => own.some((w) => k.words.includes(w)));
  return [...new Set([...kinds.flatMap((k) => k.words), ...(kinds.length > 0 ? [] : own)])];
}

/** Other products (and a city) whose names begin like a word of a kind: a FortiNAC has none of the commands of a FortiGate. */
const OTHER_NAMES = [
  ...["fortinac", "fortimail", "fortimanager", "fortianalyzer", "fortiweb", "fortiadc", "fortiauthenticator", "fortisandbox", "fortisiem"],
  ...["fortiswitch", "fortiap", "forticlient", "fortiems", "fortivoice", "fortiproxy", "fortiddos", "fortitester", "fortiportal", "almaty"],
];
const otherName = (word: string) => OTHER_NAMES.find((name) => word.startsWith(name));

/** The text names a product that is known to be none of `DEVICE_KINDS`. */
export const isOtherProduct = (text: string): boolean => tokens(text).some((w) => otherName(w) !== undefined && !w.startsWith("almaty"));

/** `pve` is in `pve01` and `PVE-ank`, but `pg` is not in `pgadmin`. */
export function matchesWord(hostWords: string[], word: string): boolean {
  const wanted = tokens(word);
  return (
    wanted.length > 0 &&
    wanted.every((w) => hostWords.some((h) => h === w || (h.startsWith(w) && (w.length >= 4 || /^\d/.test(h.slice(w.length))) && w.length >= (otherName(h)?.length ?? 0))))
  );
}

/** Whether a group belongs to the host with this text (name, folders, SSH server name). */
export function groupFits(words: string[], hostText: string): boolean {
  const host = tokens(hostText);
  return words.some((word) => matchesWord(host, word));
}

export interface CommandSection {
  /** Empty = commands without a group. */
  group: string;
  fits: boolean;
  commands: SavedCommand[];
}

/** Commands by group for one host: matching groups first, then by name. */
export function commandSections(
  commands: SavedCommand[],
  groups: { name: string; words: string[] }[],
  hostText: string,
  query: string,
  /** What the kind of the device says about a group, if it says anything. */
  speaks: (group: string) => boolean | null = () => null,
): CommandSection[] {
  const wanted = fold(query).split(/\s+/).filter(Boolean);
  const own = new Map(groups.map((g) => [g.name, g.words]));
  const sections = new Map<string, CommandSection>();
  for (const command of commands) {
    const text = fold(`${command.name} ${command.group} ${command.command} ${command.description ?? ""}`);
    if (!wanted.every((w) => text.includes(w))) continue;
    let section = sections.get(command.group);
    if (!section) {
      const words = own.get(command.group) ?? defaultWords(command.group);
      section = { group: command.group, fits: command.group !== "" && (speaks(command.group) ?? groupFits(words, hostText)), commands: [] };
      sections.set(command.group, section);
    }
    section.commands.push(command);
  }
  return [...sections.values()].sort((a, b) => Number(b.fits) - Number(a.fits) || Number(a.group === "") - Number(b.group === "") || a.group.localeCompare(b.group));
}

const MAX_NAME = 120;

/** A pasted list, one command per line. A line with `# text` names the command after it. */
export function parseCommandList(text: string): { name: string; command: string }[] {
  const found: { name: string; command: string }[] = [];
  let title = "";
  for (const line of text.split(/\r\n?|\n/).map((l) => l.trim())) {
    if (line.startsWith("#")) title = line.replace(/^#+\s*/, "");
    else if (line) {
      found.push({ name: [...(title || line).replace(/\s+/g, " ")].slice(0, MAX_NAME).join(""), command: line });
      title = "";
    }
  }
  return found;
}

/**
 * What a command file adds to the vault: commands the group does not have yet,
 * and words for groups that are new here. What exists is never changed.
 */
export function newFromFile(file: CommandLibrary, library: CommandLibrary): CommandLibrary {
  const key = (c: SavedCommand) => JSON.stringify([c.group, c.command]);
  const known = new Set(library.commands.map(key));
  const commands = file.commands.filter((c) => !known.has(key(c)) && known.add(key(c)));
  const here = new Set([...library.commands.map((c) => c.group), ...library.groups.map((g) => g.name)]);
  return { commands, groups: file.groups.filter((g) => !here.has(g.name) && commands.some((c) => c.group === g.name)) };
}

/** `---(more)---`, `--More--`, `---- More ----`, `<--- More --->` and what may follow them. */
const MORE = /^<?-{2,}\s*\(?more\b[^-]*-{2,}>?(\s*\(\d+%\))?(\s*,.*|\s+or\s.*|\s*\(q\)\s*quit.*)?$/i;
/** Extreme, Alcatel-Lucent, MikroTik, and the banner of Aruba and HPE switches. */
const OTHER_PAGERS = /^(press <space> to continue or <q> to quit:?|more\? \[next screen .*\]|-- \[q quit\|.*\]|press any key to continue\W*)$/i;
/** The last line of `less`, which systemctl, journalctl, git and Palo Alto use too. */
const LESS = /^(lines \d+(-\d+)?(\/\d+)?(\s+(\d+%|\(END\)))?|\(END\))$/;

/**
 * Whether the line of the cursor belongs to a pager: it would take the letters of
 * a command as its own keys. `fullScreen` = the program has a screen of its own.
 */
export function waitsForKey(line: string, fullScreen: boolean): boolean {
  const text = line.trim();
  return MORE.test(text) || OTHER_PAGERS.test(text) || LESS.test(text) || (fullScreen && (text === ":" || text.endsWith("(END)")));
}
