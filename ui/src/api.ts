import type { LogFile, LogLine, LogSearch, LogUsage } from "./sessionLogs";
import type { Container, DockerTab } from "./docker";
import type { JournalEntry, JournalQuery, LinuxService } from "./linuxServices";
import type { EventPage, EventQuery, ServerPorts, ServiceAction, ServiceDetail, ServiceStart, WindowsService } from "./windowsServer";
import { ask } from "@tauri-apps/plugin-dialog";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { FileEntry } from "./fileList";
import type { Handover } from "./handover";
import type { WindowTab } from "./tabWindows";
import type { PortChoices, PortGroup, PortTarget } from "./importPorts";
import { t } from "./i18n";
import { inOrder } from "./inputOrder";
import type { SharedLogin, TeamDetails, TeamFound, TeamHost, TeamLogin, TeamNode, TeamPast, TeamPlace, TeamState, TeamStoreLogin, TeamUsage } from "./team";

/** `telnet` can no longer be chosen or opened; old and imported records may still have it. */
export type Protocol = "ssh" | "sftp" | "telnet" | "rdp" | "vnc" | "web" | "serial";

/** How a serial port is set up; both ends must agree. */
export interface SerialLine {
  baud: number;
  data_bits: number;
  parity: "none" | "odd" | "even";
  stop_bits: number;
  flow: "none" | "software" | "hardware";
}

/** A serial port that is plugged in. */
export interface SerialPort {
  name: string;
  description: string | null;
}

/** What to open: a saved node or an unsaved Quick Connect endpoint. */
export type Target = {
  /** A container on the host instead of the host itself. */
  docker?: DockerTab;
} & (
  /** `management`: the host's management page instead of its connection. */
  | { kind: "node"; id: string; management?: boolean }
  | {
      kind: "adhoc";
      protocol: Protocol;
      host: string;
      port: number | null;
      username: string | null;
      password: string | null;
      /** Serial ports only. */
      serial_line?: SerialLine;
    }
);

/** A command of the command vault. */
export interface SavedCommand {
  id: string;
  name: string;
  /** May have several lines and `{{parameters}}`, see `commands.ts`. */
  command: string;
  description: string | null;
  /** Device type or any other name; empty = none. */
  group: string;
  /** Asks once more before it runs. */
  risky: boolean;
}

export interface CommandLibrary {
  commands: SavedCommand[];
  /** Groups with words of their own; see `defaultWords` for the others. */
  groups: { name: string; words: string[] }[];
}

/** A configuration with `{{variables}}`, see `configTemplate.ts`. */
export interface ConfigTemplate {
  id: string;
  name: string;
  text: string;
}

/** A sheet of an Excel or CSV file; a cell is null when Excel shows something else than what is stored. */
export interface TableFile {
  /** Empty for CSV. */
  sheets: string[];
  sheet: string | null;
  rows: (string | null)[][];
  /** Not all rows were read. */
  cut: boolean;
}

/** One question of the live monitoring and its answer. */
export interface MonitorSample {
  id: string;
  /** When it was asked (ms since the epoch). */
  at: number;
  ok: boolean;
  /** Null without an answer, or when the device only refused the connection. */
  ms: number | null;
  by: "ping" | "port";
  noName: boolean;
  /** The ping does not fit through a line on the way in one piece. */
  tooBig: boolean;
}

/** News of a route trace. */
export type TraceNews =
  | { kind: "address"; host: string; address: string }
  /** `hop` counts from 1, `question` from 0; `last`: the way ends here. */
  | { kind: "answer"; hop: number; question: number; from: string | null; ms: number | null; last: boolean }
  | { kind: "name"; address: string; name: string }
  | { kind: "end"; how: "reached" | "blocked" | "lost" }
  | { kind: "failed"; why: "no_name" | "only_ipv6" | "cannot_ping" };

/** What a ping of the live monitoring carries. */
export interface MonitorPacket {
  /** Bytes of data, without the 28 of the headers. */
  size: number;
  dontFragment: boolean;
}

export interface TftpServer {
  /** Address of this computer for the device. */
  address: string;
  /** The only address that gets an answer. */
  device: string;
  /** When it closes (ms since the epoch). */
  endsAt: number;
}

export interface SharedFolder {
  files: { name: string; size: number }[];
  /** May be more than are listed. */
  count: number;
}

export type TftpEvent =
  | { type: "stranger"; address: string }
  | { type: "write_refused" | "not_found" | "text_mode"; file: string }
  | { type: "started"; id: number; file: string; size: number }
  | { type: "progress"; id: number; sent: number }
  | { type: "finished"; id: number; ms: number }
  | { type: "failed"; id: number; reason: "no_answer" | "refused" | "stopped" | "io"; detail: string | null }
  | { type: "closing" | "closed" };

export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
  recovery: boolean;
  /** Made by a version whose keys outlive a change of the master password. */
  recoveryOld: boolean;
  passwordless: boolean;
  /** Host names and addresses are encrypted in the vault file. */
  hostsEncrypted: boolean;
  hello: HelloState;
  helloLevel: HelloLevel | null;
  /** The password was right, but the vault stays locked until somebody accepts these. */
  changes: VaultChanges | null;
}

/** What was changed in the vault file without the password; `list` holds the first ones. */
export interface VaultChanges {
  total: number;
  list: VaultChange[];
}

export interface VaultChange {
  kind: "host" | "folder" | "defaults" | "known_host" | "login" | "setting" | "seal";
  how: "added" | "changed" | "removed";
  name: string;
  was: string | null;
  now: string | null;
}

/** Windows Hello opens the vault: `lock` = only after the password was typed since the start, `start` = also at the start. */
export type HelloLevel = "lock" | "start";

/** Whether it can now. All but `off` and `ready` want the master password first, `broken` must be turned on again. */
export type HelloState = "off" | "ready" | "restarted" | "password_due" | "failed" | "broken";

export interface HelloSupport {
  windows: boolean;
  available: boolean;
  tpm: boolean;
}

export interface TreeNode {
  id: string;
  parent: string | null;
  name: string;
  isFolder: boolean;
  children: string[];
  host: string | null;
  port: number | null;
  protocol: Protocol;
  username: string | null;
  hasCredential: boolean;
  /** A password is stored for this node itself. */
  ownPassword?: boolean;
  sftpBadge: boolean;
  expanded: boolean;
  icon: string | null;
  isFavorite: boolean;
  /** Effective tab panel; null = ungrouped tab. */
  panel: string | null;
  /** Colour mark: its own or the one of a folder above. */
  color: string | null;
  /** The colour (or "no colour") is set on this node itself. */
  ownColor: boolean;
  /** Management page of an SSH host: an id of `management.ts` or an address. */
  management: string | null;
  managementUrl: string | null;
  /** Set on this node, not taken from a folder above. */
  ownManagement: boolean;
  /** Jump server its connections go through; missing = directly. */
  jump?: string | null;
  /** Kind of device that was set on this node or a folder above; see `deviceKind.ts`. */
  deviceKind?: string | null;
  /** Set on this node, not taken from a folder above. */
  ownDeviceKind?: boolean;
  /** Serial hosts only; their `host` is the port and `port` is null. */
  serialLine: SerialLine | null;
  /** Tags, those of the folders above included. */
  tags: string[];
  /** Tags set on this node itself. */
  ownTags: string[];
  /** Hosts only. */
  description: string | null;
  /** List of the team this node is from; missing on personal ones. */
  team?: string;
  /** Logged in to with a shared login of a team, whose password is not shown. */
  sharedLogin?: boolean;
}

/** One tab of a layout. */
export interface LayoutTab {
  node: string;
  /** The host's management page instead of its own connection. */
  management: boolean;
  /** The SFTP panel is open. */
  sftp: boolean;
}

/** Tabs in their order; `first`, `second` and `active` are positions in `tabs`. */
export interface Layout {
  tabs: LayoutTab[];
  splits: { first: number; second: number; direction: "row" | "column"; ratio: number }[];
  active: number | null;
}

/** Tabs opened together under one name. */
export interface Workspace {
  id: string;
  name: string;
  layout: Layout;
}

/** A saved rule that lists the matching hosts, see smartFolder.ts. */
export interface SmartFolder {
  id: string;
  name: string;
  query: string;
}

/** A program of the user in the menu of every host. */
export interface ExternalTool {
  id: string;
  name: string;
  program: string;
  /** May contain the variables of `externalTools.ts`. */
  args: string;
  /** Runs in a command window that stays open. */
  console: boolean;
}

/** Settings that can be changed on several hosts; a password is not one of them. */
export type BulkField = Exclude<keyof Settings, "credential" | "reconnect" | "health_check" | "sftp_layout">;

/** What a restore would do beyond adding hosts; the person decides about it. */
export interface BackupNotes {
  /** Programs that would be added to the menu of the hosts. */
  tools: ExternalTool[];
  /** Security settings that would be less safe than now. */
  lessSafe: ("ask_new_host_keys" | "check_rdp_certificates" | "modern_ssh_only" | "auto_lock_minutes" | "lock_closes_sessions" | "lock_with_windows")[];
}

/** What to change on every selected host; `null` leaves it as it is. */
export interface BulkChange {
  fields: BulkField[];
  settings: Partial<Settings>;
  icon: { name: string | null } | null;
  port: { port: number | null } | null;
  /** Moves the selected rows themselves; `index` is a gap in the folder's list, `null` appends. */
  move_to: { parent: string | null; index: number | null } | null;
  add_tags?: string[];
  /** Tags of a folder stay on its hosts. */
  remove_tags?: string[];
}

export interface BulkSummary {
  /** Hosts in the selection. */
  hosts: number;
  /** Ids of the hosts that get a new value. */
  changed: string[];
  moved: number;
  fields: [BulkField, number][];
  icons: number;
  ports: number;
  /** Hosts that get or lose a tag. */
  tags: number;
  /** Hosts with a new user name and a password of their own. */
  ownPasswords: number;
}

/** How a command gets to a host: found out, run directly, or typed on a device's command line. */
export type RunMode = "auto" | "exec" | "shell";

/** Where a command would go; `problem` is the error code of why it cannot. */
export interface PlannedHost {
  id: string;
  host: string;
  port: number;
  username: string;
  problem: string | null;
}

/** A host as confirmed; Rust leaves it out if it has changed since. */
export interface ConfirmedHost {
  id: string;
  host: string;
  port: number;
  username: string;
  command: string;
  mode: RunMode;
}

export interface HostResult {
  state: "done" | "timeout" | "stopped" | "question" | "closed" | "no_prompt" | "skipped" | "error";
  /** Null when there is none, as on network devices. */
  code: number | null;
  text: string;
  truncated: boolean;
  /** Typed on the command line of a device. */
  shell: boolean;
  /** What the device asked; it is never answered. */
  question: string | null;
  error: AppError | null;
  ms: number;
}

export type BulkRunEvent = { type: "started"; id: string } | { type: "finished"; id: string; result: HostResult };

/** Firewalls that can say which rule some traffic hits. */
export type FirewallKind = "fortigate" | "paloalto" | "juniper";
export type Transport = "tcp" | "udp" | "icmp";

/** Traffic to ask a firewall about; the fields are text as typed. */
export interface PolicyQuery {
  source: string;
  sourcePort: number;
  destination: string;
  destinationPort: number;
  protocol: Transport;
  /** Incoming interface (FortiGate) or source zone. */
  from: string;
  to: string;
  vdom: string;
}

/** The firewall as shown to the person; Rust refuses it if it has changed since. */
export type FirewallTarget = Pick<PlannedHost, "id" | "host" | "port" | "username">;

export interface PolicyAnswer {
  verdict: "allow" | "deny" | "matched" | "no_rule" | "unclear";
  rule: string | null;
  action: string | null;
}

/** A FortiGate rule as the newest configuration backup has it. */
export interface StoredRule {
  name: string | null;
  action: string;
  disabled: boolean;
  lines: string[];
  /** Unix seconds. */
  checkedAt: number;
}

export interface QueryResult {
  state: HostResult["state"];
  answer: PolicyAnswer | null;
  text: string;
  question: string | null;
  stored: StoredRule | null;
}

export interface CaptureRequest {
  interface: string;
  filter: string;
  count: number;
  vdom: string;
}

export interface CaptureResult {
  state: HostResult["state"];
  /** To save the packets; null without any. */
  id: string | null;
  packets: number;
  /** The first of them; `at` in microseconds since 1970. */
  listed: { at: number; interface: string; direction: "in" | "out" | null; summary: string }[];
  broken: number;
  cut: number;
  dropped: number;
  truncated: boolean;
  /** Lines that were not understood. */
  other: string[];
  question: string | null;
}

/** Device families whose configuration can be backed up. */
export type ConfigKind = "huawei" | "juniper" | "cisco" | "fortigate" | "paloalto";

/** A stored configuration without its text. Times are Unix seconds. */
export interface ConfigVersion {
  id: string;
  nodeId: string;
  takenAt: number;
  /** When it was last seen unchanged. */
  checkedAt: number;
  /** Bytes it takes in the vault. */
  stored: number;
  kind: ConfigKind;
  /** Name and address of the connection then. */
  name: string;
  host: string;
  /** The line a configuration ends with was there. */
  complete: boolean;
  /** What the device says about its last change. */
  note: string | null;
  lines: number;
  bytes: number;
  /** Since the one before it; null for the first one. */
  added: number | null;
  removed: number | null;
}

/** A device as confirmed; Rust picks the commands for its kind. */
export interface ConfirmedDevice<Kind = ConfigKind> {
  id: string;
  host: string;
  port: number;
  username: string;
  kind: Kind;
}

export interface DeviceReport {
  /** The first three are good ones, the others say why there is no configuration. */
  state: "first" | "same" | "changed" | "not_config" | "too_long" | "not_stored" | Exclude<HostResult["state"], "done">;
  version: string | null;
  before: string | null;
  added: number;
  removed: number;
  /** The line a configuration ends with is missing. */
  cut: boolean;
  /** What the device wrote or asked instead. */
  answer: string | null;
  error: AppError | null;
  /** The failure in one word, as the list keeps it. */
  problem: DailyTried["problem"];
  ms: number;
}

/** What came of a device in the list the last time. */
export interface DailyTried {
  /** When it was read, in Unix seconds. */
  readAt: number | null;
  /** When it could not be read; null if it was read since then. */
  failedAt: number | null;
  problem: "login" | "held" | "key_unknown" | "key_changed" | "unreachable" | "cut_off" | "no_config" | "other" | null;
  /** The device was not reached: it is tried again on the same day. */
  again: boolean;
}

/** The devices whose configuration is backed up and what came of them. */
export interface DailyBackup {
  /** They are read once a day by themselves. */
  enabled: boolean;
  /** Folders and hosts that are in the list or left out, see `isChosen`. */
  marks: Record<string, boolean>;
  tried: Record<string, DailyTried>;
  /** Devices in which the daily run found a change nobody has looked at yet. */
  unseen: string[];
  /** There is a new problem somebody has to do something about. */
  unseenProblem: boolean;
  /** Stopped by hand: it rests for that day. */
  stoppedAt: number | null;
}

export type ConfigBackupEvent = { type: "started"; id: string } | { type: "finished"; id: string; result: DeviceReport };

/** Device families whose tables can be read. */
export type NetKind = "huawei" | "juniper" | "cisco" | "nexus" | "fortigate" | "paloalto" | "arista" | "comware" | "aruba" | "arubacx";
/** The ports of a device, or where something is plugged in. */
export type NetScope = "ports" | "where";

/** The lines every kind is sent, in their order. */
export interface NetCommands {
  kind: NetKind;
  ports: string[];
  where: string[];
}

export interface NetPort {
  name: string;
  /** Nothing can be plugged in: a VLAN interface, a loopback. */
  logical: boolean;
  /** Null where the device does not say. */
  enabled: boolean | null;
  up: boolean | null;
  /** In the device's own words. */
  status: string;
  vlan: string;
  speed: string;
  description: string;
  /** The bundle it is a member of. */
  group: string | null;
  /** Counters above zero by the device's own names. */
  errors: [string, number][];
  note: string;
}

export interface NetMac {
  /** Twelve lower-case digits, as everywhere here. */
  mac: string;
  vlan: string;
  port: string;
  /** The device's own address. */
  own: boolean;
}

export interface NetArp {
  ip: string;
  mac: string;
  port: string;
  own: boolean;
}

export interface NetNeighbour {
  port: string;
  device: string;
  chassis: string;
  remotePort: string;
  address: string;
  role: "network" | "ap" | "phone" | "station" | "unknown";
}

/** The answer to one command. */
export interface NetAnswer {
  part: "ports" | "descriptions" | "errors" | "groups" | "neighbours" | "macs" | "arp";
  command: string;
  state: "read" | "refused" | "cut";
  rows: number;
  /** Lines nobody understood, not all of them if there are very many. */
  unread: string[];
  unreadTotal: number;
  /** The beginning as it came. */
  raw: string;
}

export interface NetTables {
  ports: NetPort[];
  macs: NetMac[];
  arp: NetArp[];
  neighbours: NetNeighbour[];
  answers: NetAnswer[];
}

export interface NetReport {
  state: HostResult["state"];
  truncated: boolean;
  question: string | null;
  error: AppError | null;
  /** The name in the device's prompt. */
  device: string | null;
  tables: NetTables | null;
  ms: number;
}

export type NetReadEvent = { type: "started"; id: string } | { type: "finished"; id: string; result: NetReport };

export interface ConfigDiff {
  added: number;
  removed: number;
  parts: {
    /** Lines the part is inside of, the outermost first. */
    section: string[];
    lines: { change: "same" | "removed" | "added"; old: number | null; new: number | null; text: string }[];
  }[];
  /** Too many changes to show all. */
  cut: boolean;
}

/** A line of a stored configuration. */
export interface ConfigHit {
  line: number;
  text: string;
  /** Lines it is inside of, the outermost first. */
  section: string[];
}

/** What a search found in the newest configuration of a device. */
export interface ConfigFound {
  nodeId: string;
  version: string;
  /** The first ones; `total` counts all. */
  hits: ConfigHit[];
  total: number;
  /** The VLAN is only part of ranges that let (nearly) every VLAN through. */
  wide: boolean;
}

export interface AuditPart {
  must: string[];
  must_not: string[];
}

export interface AuditRule {
  /** A word for the rules that come with the app. */
  id: string;
  /** Empty for those; their names are translated. */
  name: string;
  parts: Partial<Record<ConfigKind, AuditPart>>;
}

export interface AuditRules {
  /** Rules that come with the app and are switched off. */
  off: string[];
  own: AuditRule[];
}

export interface AuditVerdict {
  ok: boolean;
  /** Half a configuration: nothing certain can be said. */
  unsure: boolean;
  findings: ({ type: "present"; hit: ConfigHit } | { type: "missing"; pattern: string })[];
}

export interface ConfigAudit {
  rules: AuditRule[];
  /** `verdicts` in the order of `rules`; null if a rule is not for this maker. */
  devices: { nodeId: string; version: string; verdicts: (AuditVerdict | null)[] }[];
}

/** What devices are read for. */
export type ReadPurpose = { type: "before"; name: string; /** Read again for this one instead of starting a new check. */ check: string | null } | { type: "after"; check: string } | { type: "inventory" };

export interface ReadReport {
  /** `partly`: some commands were answered; `not_understood`: nothing was stored; the others say why there is nothing. */
  state: "read" | "partly" | "not_understood" | "too_long" | "not_stored" | Exclude<HostResult["state"], "done">;
  /** Why it ended early. */
  ended: "too_long" | Exclude<HostResult["state"], "done"> | null;
  answered: number;
  understood: number;
  asked: number;
  /** The beginning of what was not understood, or what the device asked. */
  answer: string | null;
  error: AppError | null;
  ms: number;
}

export type ReadEvent = { type: "started"; id: string } | { type: "finished"; id: string; result: ReadReport };

/** A device as it was read. Times are Unix seconds. */
export interface ReadDevice {
  nodeId: string;
  phase: "before" | "after";
  takenAt: number;
  kind: ConfigKind;
  name: string;
  host: string;
}

export interface DeviceCheck {
  id: string;
  name: string;
  createdAt: number;
  devices: ReadDevice[];
}

export type CheckTopic = "interfaces" | "neighbours" | "bgp" | "ospf" | "routes" | "macs";

export interface TopicDiff {
  topic: CheckTopic;
  command: string;
  /** `lines`: nothing was understood, the lines are compared as they are. */
  compared: "read" | "lines" | "missing";
  /** How many things were understood, before and after. */
  rows: [number, number];
  changes: { key: string; before: string | null; after: string | null; worse: boolean }[];
  /** Lines that were not understood and are only in one of the readings. */
  gone: string[];
  new: string[];
}

export interface ComparedDevice {
  nodeId: string;
  name: string;
  host: string;
  kind: ConfigKind;
  before: number | null;
  after: number | null;
  topics: TopicDiff[];
}

/** A command and what the device wrote. */
export type DeviceAnswer = [command: string, text: string];

export interface InventoryDevice extends ReadDevice {
  /** Its own name for itself. */
  hostname: string | null;
  version: string | null;
  patch: string | null;
  /** Seconds since it was started, when it was read. */
  uptime: number | null;
  /** More than one for a stack or a cluster. */
  units: { name: string | null; model: string | null; serial: string | null }[];
}

export interface RecentEntry {
  nodeId: string;
  /** Unix time in milliseconds. */
  connectedAt: number;
}

/** A folder on a server; `host` null: offered on every server. */
export interface FolderBookmark {
  host: string | null;
  path: string;
}

/** A file of a transfer in the queue; `part` is its name within the transfer. */
export interface QueuedFile {
  job: string;
  part: string;
}

export interface Account {
  id: number;
  name: string;
}

export interface EntryAccess {
  path: string;
  is_dir: boolean;
  /** Permission bits with setuid, setgid and sticky. */
  mode: number | null;
  uid: number | null;
  gid: number | null;
}

export interface AccessInfo {
  entries: EntryAccess[];
  users: Account[];
  groups: Account[];
}

/** Bits in neither mask stay as they are. */
export interface AccessChange {
  set: number;
  clear: number;
  owner: string | null;
  group: string | null;
  recursive: boolean;
}

export interface AccessResult {
  done: number;
  failed: number;
  /** The first that failed, and why. */
  first: string | null;
  reason: string | null;
  /** A missing right was a reason; sudo may help. */
  denied: boolean;
}

export type OverwritePolicy = "ask" | "overwrite" | "skip";

export interface AppSettings {
  general: {
    /** Id from `themes.ts`, or `system`. */
    theme: string;
    /** Id from `looks.ts`; `null` until the first start of a version with looks. */
    look: string | null;
    /** Everything is shown, not only what most people need; `null` until the first start of a version with this choice. */
    advanced: boolean | null;
    /** Offer the team lists without having one, see `teamOffered`. */
    team_lists: boolean;
    restore_sessions: boolean;
    confirm_on_close: boolean;
    tab_show_protocol: boolean;
    host_check_auto: boolean;
    /** 0 = manual only. */
    host_status_interval_secs: number;
    /** UI language code (`en`, `tr`, …); `null` until chosen on first run. */
    language: string | null;
    /** Look for a newer release after the start, at most once a day. */
    check_updates_on_startup: boolean;
    /** Offer betas too; without effect in the Microsoft Store copy. */
    beta_updates: boolean;
    /** A second start brings the open window to the front. Read by Rust at startup. */
    single_instance: boolean;
    /** Neon sign while the app starts. */
    startup_animation: boolean;
    /** Fluorescent sound of that sign. */
    startup_sound: boolean;
  };
  terminal: { theme: string; font_family: string; font_size: number; scrollback: number; right_click_paste: boolean; copy_on_select: boolean; highlight: boolean; paste_confirm: "always" | "devices" | "never"; unsaved_warning: boolean };
  /** `speed_limit_kb`: KB per second for all transfers together, 0 = no limit. */
  sftp: { default_local_dir: string | null; show_hidden: boolean; overwrite: OverwritePolicy; speed_limit_kb: number; /** null: none, or the vault is locked */ bookmarks: FolderBookmark[] | null };
  /** Windows shares; `require_encryption`: only over an encrypted connection. */
  smb: { enabled: boolean; require_encryption: boolean };
  display: { auto_reconnect: boolean; reconnect_attempts: number };
  security: {
    auto_lock_minutes: number;
    /** Off: the SSH key of a new host is saved without asking. */
    ask_new_host_keys: boolean;
    /** Off: embedded RDP connects without looking at the server's certificate. */
    check_rdp_certificates: boolean;
    /** Off: outdated SSH algorithms are used when a device offers nothing newer. */
    modern_ssh_only: boolean;
    /** Off: sessions go on behind the lock screen. */
    lock_closes_sessions: boolean;
    /** Lock when Windows locks its screen. */
    lock_with_windows: boolean;
  };
  /** SSH session logging (terminal output only). */
  logging: {
    ssh_auto_log: boolean;
    dir: string | null;
    strip_ansi: boolean;
    timestamps: boolean;
    /** Limits of the logs that start by themselves; 0 = none. */
    max_file_mb: number;
    max_file_lines: number;
    max_total_mb: number;
    keep_days: number;
  };
  /** Automatic encrypted backups; `keep` = number of files, `dir` null = `backups/` in the data folder. */
  backup: { enabled: boolean; frequency: "daily" | "weekly"; keep: number; dir: string | null };
  /** Ready-made command packs switched on or off, see `packs.ts`. */
  commands: { packs: Record<string, boolean> };
}

export const DEFAULT_SETTINGS: AppSettings = {
  general: {
    theme: "dark",
    look: null,
    advanced: null,
    team_lists: false,
    restore_sessions: false,
    confirm_on_close: true,
    tab_show_protocol: false,
    host_check_auto: false,
    host_status_interval_secs: 60,
    language: null,
    check_updates_on_startup: true,
    beta_updates: false,
    single_instance: true,
    startup_animation: true,
    startup_sound: true,
  },
  terminal: { theme: "", font_family: "Cascadia Mono, Consolas, monospace", font_size: 14, scrollback: 5000, right_click_paste: true, copy_on_select: false, highlight: true, paste_confirm: "always", unsaved_warning: true },
  sftp: { default_local_dir: null, show_hidden: false, overwrite: "ask", speed_limit_kb: 0, bookmarks: null },
  smb: { enabled: true, require_encryption: false },
  display: { auto_reconnect: true, reconnect_attempts: 3 },
  security: { auto_lock_minutes: 0, ask_new_host_keys: true, check_rdp_certificates: true, modern_ssh_only: false, lock_closes_sessions: false, lock_with_windows: false },
  logging: { ssh_auto_log: false, dir: null, strip_ansi: true, timestamps: false, max_file_mb: 10, max_file_lines: 100_000, max_total_mb: 1000, keep_days: 0 },
  backup: { enabled: false, frequency: "daily", keep: 10, dir: null },
  commands: { packs: {} },
};

/** Outcome of the last automatic (or "back up now") runs; times are Unix seconds. */
export interface BackupRun {
  lastSuccess: number | null;
  lastFile: string | null;
  /** Found when the last file was opened again after writing; null = written by a version that did not check. */
  lastHosts: number | null;
  lastFolders: number | null;
  lastErrorAt: number | null;
  /** Message, `no_password` or `unreadable`. */
  lastError: string | null;
}

export interface AutoBackupStatus extends BackupRun {
  hasPassword: boolean;
  defaultDir: string;
}

export interface AppInfo {
  portable: boolean;
  /** Installed from the Microsoft Store; updates come from there too. */
  store: boolean;
  dataDir: string;
  version: string;
  /** RDP tabs can use the Windows RDP control (mstscax). */
  nativeRdp: boolean;
  /** Shares of a host can be opened in File Explorer (Windows). */
  smbShares: boolean;
  /** Language chosen in the installer; `null` for Store and portable copies. */
  setupLanguage: string | null;
}

/** Login typed in the share login window; used once, never stored. */
export type SmbCredentials = { username: string; domain: string | null; password: string } | { windowsSession: true };

export type SmbOpened =
  | { status: "opened"; path: string; elevated: boolean }
  | { status: "credentials_required"; username: string | null; domain: string | null };

/** A release newer than the running app. */
export interface UpdateInfo {
  currentVersion: string;
  /** null: the Microsoft Store has a newer version but does not say which. */
  latestVersion: string | null;
  publishedAt: string | null;
  /** Markdown; show it as text only. */
  notes: string;
  releaseUrl: string;
  portable: boolean;
  /** Not a stable version. */
  beta: boolean;
  /** Downloaded and installed by the app through the Microsoft Store. */
  store: boolean;
  /** Whether a copy from GitHub can download and install it by itself; `manual`: only on the download page. */
  inApp: "ready" | "network_folder" | "read_only" | "manual";
  packages: { name: string; url: string; size: number }[];
  /** The user chose to skip this version. */
  dismissed: boolean;
}

/** What the first start of a beta has to tell. */
export interface BetaNotice {
  version: string;
  /** Path of the copy of the vault; null: it could not be made. */
  copy: string | null;
}

/** How a download or an installation by the Microsoft Store ended. */
export type StoreOutcome = "done" | "cancelled" | "no_update" | "low_battery" | "wifi_needed" | "failed";

/** How a download or an installation of a copy from GitHub ended. */
export type SelfOutcome = "done" | "changed" | "unverifiable" | "unsigned" | "damaged" | "unknown_package" | "does_not_start" | "unreachable" | "no_space" | "failed";

export type UpdateCheckResult =
  | { status: "up_to_date" }
  | { status: "update_available"; update: UpdateInfo }
  | { status: "error"; reason: "no_release" | "refused" | "unreachable" | "bad_answer" | "store" }
  /** Automatic checks only: not done or failed. */
  | { status: "skipped" };

/** Which adapter of this computer leads to a host. */
export type NetworkWay =
  | { kind: "wired" | "wifi" | "mobile" | "vpn" | "other"; /** Name in the settings of the system. */ name: string; description: string; /** Of this computer in that network. */ address: string }
  | { kind: "this_computer" | "no_route" | "name_not_found" };

export interface HostStatus {
  nodeId: string;
  /** `port_closed`: the device refused; `port_silent`: it answers ping only; `network_silent`: not asked, nothing in its network answers. */
  state: "online" | "port_closed" | "port_silent" | "no_reply" | "name_not_found" | "network_silent";
  latencyMs: number | null;
}

export interface PortResult {
  port: number;
  state: "open" | "closed" | "timeout";
  latencyMs: number | null;
  reason: string | null;
}

/** What an import could not take over; the text is `import.warn.<code>`. */
export interface ImportWarning {
  code: string;
  line: number;
  name: string;
  value: string;
  n: number;
}

export interface ImportReport {
  folder: string;
  folders: number;
  connections: number;
  credentials: number;
  warnings: ImportWarning[];
  /** Hosts that came with a port only, and what they became. */
  byPort: PortGroup[];
  /** What a restore did with the app settings. */
  settings: "not_asked" | "not_in_backup" | "restored" | "backups_off";
}

/** `http`: not encrypted; `certificate`: any certificate is accepted. */
export type LoginExposed = "http" | "certificate";

export interface WebTabOpened {
  label: string;
  login: { kind: "byHand" } | { kind: "filled"; exposed: LoginExposed | null } | { kind: "ask"; exposed: LoginExposed };
}

export interface WebBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ImportPreview {
  folders: number;
  connections: number;
  credentials: number;
  warnings: ImportWarning[];
  byPort: PortGroup[];
}

export interface Tree {
  roots: string[];
  nodes: TreeNode[];
}

/** Where the password of a login comes from. */
export type PasswordSource =
  | { kind: "own" }
  | { kind: "device"; name: string }
  | { kind: "folder"; name: string }
  | { kind: "domain"; name: string }
  | { kind: "shared"; name: string }
  | { kind: "defaults" };

/** The default login as typed; `password` null keeps the stored one. */
export interface DefaultLogin {
  username: string | null;
  domain: string | null;
  password: string | null;
}

/** A host or folder that stores the present default password as its own. */
export interface LoginCarrier {
  id: string;
  /** Folders above it, from the outside in. */
  path: string[];
  username: string | null;
  /** Hosts that log in with this password. */
  hosts: number;
  /** Those of them with another user name or domain than the default one. */
  otherUsers: number;
  /** Everything that uses it has the default login. */
  sameLogin: boolean;
}

/** What a login of the device password list is for. */
export type LoginProtocol = "ssh" | "web" | "rdp" | "vnc";

/** Login of one device; the password stays in the vault. */
export interface DeviceLogin {
  id: string;
  ip: string | null;
  host: string | null;
  /** null = for every connection to this address. */
  protocol: LoginProtocol | null;
  /** Empty when the device only has a password. */
  username: string;
}

export interface DeviceList {
  /** `hosts`: connections of the tree the entry is for. */
  entries: (DeviceLogin & { hosts: number })[];
  /** The vault has a master password; without one nothing can be added. */
  protected: boolean;
}

/** Column of a file for each part of a login; `all`: protocol of rows without one. */
export interface DeviceColumns {
  ip: number | null;
  host: number | null;
  protocol: number | null;
  username: number | null;
  password: number | null;
  all: LoginProtocol | null;
}

/** An Excel or CSV file before its columns are mapped; never any cell text. */
export interface DeviceFile {
  sheets: string[];
  sheet: string | null;
  columns: { index: number; letter: string; title: string | null; filled: number }[];
  suggested: DeviceColumns;
  rows: number;
  stamp: string;
}

export interface DeviceImportRequest {
  path: string;
  sheet: string | null;
  map: DeviceColumns;
  /** Protocols picked for single rows, by row number. */
  protocols: Record<number, LoginProtocol>;
  stamp: string;
}

export interface DeviceImportItem {
  line: number;
  ip: string | null;
  host: string | null;
  protocol: LoginProtocol | null;
  username: string;
  status: "new" | "changed" | "same" | "conflict";
  hosts: number;
  /** The address has several users without a protocol. */
  repeated: boolean;
  /** Stored as a number in Excel: leading zeros are lost. */
  number: boolean;
  /** White space at the start or the end of the password. */
  spaces: boolean;
}

export type DeviceSkipReason = "no_address" | "bad_address" | "no_password" | "unknown_protocol" | "unusable";

export interface DeviceImportPreview {
  items: DeviceImportItem[];
  skipped: { line: number; reason: DeviceSkipReason }[];
  /** Entries of the list that are not in the file. */
  missing: DeviceLogin[];
  connections: number;
  covered: number;
}

export interface DeviceImported {
  added: number;
  changed: number;
  removed: number;
  list: DeviceList;
}

/** Parts of a login that are not stored. */
export interface MissingLogin {
  username: boolean;
  password: boolean;
  /** Logins the device list has for this address; the person picks one. */
  choices?: DeviceLogin[];
}

/** Login typed at the connect prompt; only the parts that were asked for. */
export interface TypedLogin {
  username: string | null;
  password: string | null;
  /** Entry of the device list chosen instead of typing. */
  device?: string;
}

export interface JumpAnswer {
  login?: TypedLogin;
  /** One per prompt. */
  answers?: string[];
  /** The host key is trusted. */
  trust?: boolean;
}

export interface RevealedPassword {
  password: string;
  source: PasswordSource;
}

/** Login for a Windows domain; the password stays in the vault. */
export interface DomainCredential {
  id: string;
  /** Short and DNS names of the domain, at least one. */
  names: string[];
  username: string;
}

export type Inh<T> = "inherit" | { value: T };
export type SshAuth = "password" | "agent" | { private_key: { path: string } };
export type LineEnding = "lf" | "crlf";

/** A remote text file opened for editing; `content` always has `\n` line endings. */
export interface RemoteText {
  content: string;
  size: number;
  lineEnding: LineEnding;
  /** The file has more than one kind of line ending; saving makes them equal. */
  mixed: boolean;
  /** Identifies the content on the server. */
  version: string;
}

/** What the server has after a save. */
export interface SavedText {
  size: number;
  version: string;
}

/** `general`: as the setting `modern_ssh_only` says. */
export type SshAlgorithms = "general" | "allow_old" | "modern_only";
export type SftpAccess = "auto" | "on" | "off";
/** `embedded_native` (the Windows RDP control) exists only on Windows. */
export type RdpMode = "embedded" | "external_mstsc" | "embedded_native";
export type RdpResolution = "fit_to_window" | "fullscreen" | { fixed: { width: number; height: number } };
export type WebEngine = "embedded_web_view" | "external_chrome";

/** Sparse, inheritable settings layer (mirrors `rustremote_core::Settings`). */
export interface Settings {
  protocol: Inh<Protocol>;
  username: Inh<string | null>;
  domain: Inh<string | null>;
  credential: Inh<string | null>;
  ssh_auth: Inh<SshAuth>;
  auto_open_sftp: Inh<boolean>;
  sftp_access: Inh<SftpAccess>;
  sftp_layout: Inh<unknown>;
  reconnect: Inh<unknown>;
  rdp_mode: Inh<RdpMode>;
  rdp_resolution: Inh<RdpResolution>;
  rdp_no_nla?: Inh<boolean>;
  rdp_no_sound?: Inh<boolean>;
  rdp_no_clipboard?: Inh<boolean>;
  vnc_view_only: Inh<boolean>;
  vnc_no_clipboard?: Inh<boolean>;
  web_engine: Inh<WebEngine>;
  web_ignore_cert_errors: Inh<boolean>;
  web_auto_login: Inh<boolean>;
  /** Missing in data from older versions. */
  management?: Inh<string | null>;
  /** An id of `DEVICE_KINDS` or `other`; null = not said, so recognised by itself. */
  device_kind?: Inh<string | null>;
  serial_line?: Inh<SerialLine>;
  /** Id of the jump server; null = connect directly. */
  jump?: Inh<string | null>;
  /** Whether outdated SSH algorithms may be used. */
  ssh_algorithms?: Inh<SshAlgorithms>;
  panel: Inh<string | null>;
  /** Missing in data from older versions. */
  color?: Inh<string | null>;
  health_check: Inh<unknown>;
}

export interface ResolvedSettings {
  protocol: Protocol;
  username: string | null;
  domain: string | null;
  credential: string | null;
  ssh_auth: SshAuth;
  auto_open_sftp: boolean;
  sftp_access: SftpAccess;
  rdp_mode: RdpMode;
  rdp_resolution: RdpResolution;
  rdp_no_nla?: boolean;
  rdp_no_sound?: boolean;
  rdp_no_clipboard?: boolean;
  vnc_view_only: boolean;
  vnc_no_clipboard?: boolean;
  web_engine: WebEngine;
  web_ignore_cert_errors: boolean;
  web_auto_login: boolean;
  management?: string | null;
  device_kind?: string | null;
  serial_line?: SerialLine;
  jump?: string | null;
  ssh_algorithms?: SshAlgorithms;
  panel: string | null;
  color?: string | null;
}

export interface NodeDetail {
  id: string | null;
  name: string;
  isFolder: boolean;
  host: string;
  port: number | null;
  description: string;
  settings: Settings;
  inherited: ResolvedSettings;
  hasOwnPassword: boolean;
  /** Where the effective password comes from. */
  credentialState: "own" | "inherited" | "none";
  /** Login used when connecting; for saved RDP connections and hosts in the device list. */
  login: {
    username: string | null;
    domain: string | null;
    source: PasswordSource | null;
    /** The host names a domain, but no domain login applies. */
    miss: { kind: "noEntry" | "otherUser"; domain: string } | null;
    /** Users the device list has for this host when it cannot decide. */
    choices: string[];
  } | null;
  icon: string | null;
  /** Tags of the node itself. */
  tags: string[];
  /** Tags from the folders above. */
  inheritedTags: string[];
}

export type PasswordChange = { action: "keep" } | { action: "clear" } | { action: "set"; value: string };

export interface NodeInput {
  name: string;
  host: string;
  port: number | null;
  description: string;
  settings: Settings;
  password: PasswordChange;
  icon?: string | null;
  /** Left out: the tags stay as they are. */
  tags?: string[];
}

/** Folder or host of a team list for the editor. */
export interface TeamNodeDetail {
  detail: NodeDetail;
  /** Own choice of login; null = that of the folder. */
  login: TeamLogin | null;
  folderLogin: TeamLogin;
  /** As it is in the list; goes back with the change. */
  before: TeamNode | null;
  /** Domains this person has a login for. */
  domains: string[];
  shared: SharedLogin[];
}

export interface TeamNodeInput {
  name: string;
  host: string;
  port: number | null;
  description: string;
  settings: Settings;
  icon: string | null;
  tags: string[];
  login: TeamLogin | null;
}

/** Asked by the SSH server during the login, e.g. for a one-time code. */
/** A port of this computer that leads through an SSH host to `host:port`. */
export interface Tunnel {
  id: string;
  /** Empty = none given. */
  name: string;
  /** Id of the SSH host. */
  via: string;
  /** As the SSH host sees it: `127.0.0.1` is that host itself. */
  host: string;
  port: number;
  local_port: number;
}

/** Why the last connection through a tunnel failed. */
export type TunnelProblem = "denied" | "unreachable";

export type TunnelEvent =
  | ({ type: "loginQuestion" } & LoginQuestion)
  | { type: "state"; connections: number; bytes: number; problem: TunnelProblem | null }
  /** `lost`: because the SSH connection ended. */
  | { type: "closed"; lost: boolean };

export interface LoginQuestion {
  id: string;
  /** Texts of the server; may be empty. */
  title: string;
  text: string;
  prompts: { text: string; hidden: boolean }[];
}

/** How an SSH session agreed on its encryption keys. */
export interface KeyExchange {
  /** SSH name of the method. */
  algorithm: string;
  postQuantum: boolean;
}

/** An SSH agent of this computer; `keys` is null when it does not run. */
export interface SshAgent {
  kind: "openssh" | "pageant" | "socket";
  keys: { algorithm: string; comment: string; fingerprint: string }[] | null;
}

export type TerminalEvent =
  | { type: "data"; bytes: number[] }
  | { type: "exit"; code: number }
  | { type: "closed" }
  | { type: "sftpSupport"; supported: boolean }
  | { type: "serverId"; id: string }
  | ({ type: "loginQuestion" } & LoginQuestion)
  | { type: "weakCrypto"; algorithms: string[] }
  | ({ type: "keyExchange" } & KeyExchange)
  | { type: "portLost"; error: string }
  /** The terminal asks for a password that is stored, or no longer does. */
  | { type: "passwordPrompt"; waiting: boolean }
  | { type: "logStarted"; path: string }
  | { type: "logError"; error: string }
  /** The last event before the tab moves to another window. */
  | { type: "held" };

export type RemoteEntry = FileEntry;

/** What a path is, with links followed. */
export interface PathStat {
  is_dir: boolean;
  size: number;
}

/** Content of a folder on this computer; `parent` is null for a drive or `/`. */
export interface LocalFolder {
  path: string;
  parent: string | null;
  entries: FileEntry[];
}

export interface TransferProgress {
  transferred: number;
  total: number | null;
}

/** Structured error returned by every Rust command. */
export interface AppError {
  code: string;
  message: string;
  /** Why an RDP connection failed, when that is known. */
  rdpProblem?: DisconnectKind | null;
  host?: string;
  port?: number;
  fingerprint?: string;
  /** With `device_choice`. */
  choices?: DeviceLogin[];
  noUsername?: boolean;
  /** With `team_address`; `team_first_use` has only the new one. */
  oldAddress?: string;
  newAddress?: string;
  /** With `team_domain`. */
  domain?: string;
  /** With `team_no_access`. */
  name?: string;
  /** With `team_offline`. */
  days?: number;
  /** With `jump_*`: name of the jump server. */
  jump?: string;
  /** With `jump_failed`: what went wrong there. */
  cause?: AppError;
}

export function isAppError(err: unknown): err is AppError {
  return typeof err === "object" && err !== null && "code" in err && "message" in err;
}

export const errorCode = (err: unknown): string | null => (isAppError(err) ? err.code : null);

/** How the SMB commands name a host. */
const smbTarget = (target: Target) => ({
  nodeId: target.kind === "node" ? target.id : null,
  hostOverride: target.kind === "node" ? null : target.host,
  quickConnect: target.kind === "node" ? null : { protocol: target.protocol, username: target.username, password: target.password },
});

function progressChannel(onProgress: (p: TransferProgress) => void) {
  const channel = new Channel<TransferProgress>();
  channel.onmessage = onProgress;
  return channel;
}

/** Run a transfer command under a new id; aborting the signal stops it in Rust, which deletes partial files. */
async function cancellable<T>(signal: AbortSignal, run: (transferId: string) => Promise<T>): Promise<T> {
  const transferId = crypto.randomUUID();
  const stop = () => void invoke<void>("sftp_cancel", { transferId }).catch(() => undefined);
  signal.addEventListener("abort", stop);
  try {
    signal.throwIfAborted();
    return await run(transferId);
  } finally {
    signal.removeEventListener("abort", stop);
  }
}

/** System the import window reads. */
export type VirtualSource = "proxmox" | "proxmox_datacenter" | "vmware" | "nutanix";

/** A stored login for the address of such a system; without an id it is the one of the SSH host. */
export interface VirtualLogins {
  logins: { id: string | null; username: string; token: boolean }[];
  /** The vault has a master password, so a login can be saved. */
  protected: boolean;
}

export type VirtualLoginChoice = { kind: "device"; id: string } | { kind: "host" } | { kind: "typed"; username: string; secret: string; save: boolean };

export interface VirtualUpdate {
  from: string;
  to: string;
}

/** A server or guest and how it stands to the tree. */
export interface VirtualRow {
  key: string;
  kind: "node" | "controller" | "vm" | "container";
  name: string;
  node: string;
  vmid: number | null;
  running: boolean;
  windows: boolean;
  addresses: string[];
  noAddress: "stopped" | "no_agent" | "denied" | "cluster" | "unknown" | null;
  tags: string[];
  status: "new" | "deleted" | "exists" | "same" | "changed";
  /** Its cluster in a Datacenter Manager. */
  cluster: string | null;
  id: string | null;
  path: string | null;
  rename: VirtualUpdate | null;
  readdress: VirtualUpdate | null;
}

/** A cluster of a Datacenter Manager. */
export interface VirtualCluster {
  name: string;
  /** Why it was not read itself. */
  problem: "not_listed" | "no_login" | "refused" | "second_factor" | "denied" | "certificate" | "other_cluster" | "unreachable" | null;
  /** Running guests whose address only the cluster itself knows. */
  unknown: number;
  /** One of its nodes. */
  address: string;
}

/** Which server to read, and how. */
export interface VirtualRequest {
  source: VirtualSource;
  address: string;
  login: VirtualLoginChoice;
  trust: string | null;
}

/** Machines asked so far. */
export type VirtualProgress = { done: number; total: number };

export interface VirtualInventory {
  id: string;
  name: string;
  rows: VirtualRow[];
  gone: { id: string; path: string }[];
  templates: number;
  folder: string | null;
  /** Only from a Datacenter Manager. */
  clusters: VirtualCluster[];
}

export interface VirtualSelection {
  target: { folder: string } | { new: string };
  /** Name of the folder for the guests. */
  guests: string;
  add: { key: string; host: string; protocol: "ssh" | "rdp" | null; name: string | null }[];
  rename: string[];
  readdress: string[];
  tags: boolean;
}

/** What an IP scan would do. */
export interface ScanPlan {
  first: string;
  last: string;
  count: number;
  /** Addresses of the internet. */
  public: boolean;
  /** Longest time it takes. */
  seconds: number;
  /** Without it, hosts that answer only to a ping stay unseen. */
  can_ping: boolean;
}

/** An address that answers, with its open ports; a target when the port says for sure what it is. */
export interface ScanHost {
  address: string;
  open: { port: number; target: PortTarget | null }[];
}

export type ScanNews = { kind: "progress"; percent: number } | ({ kind: "host" } & ScanHost) | { kind: "name"; address: string; name: string };

/** A deleted host or folder that can still be restored. */
export interface DeletedNode {
  id: string;
  name: string;
  isFolder: boolean;
  /** Address of a host. */
  host: string;
  /** Name and address of the hosts in a folder. */
  hosts: [string, string][];
  /** Folders it was in, from the top. */
  folders: string[];
  /** In milliseconds. */
  deletedAt: number;
  /** When it goes for good. */
  endsAt: number;
  /** Its folder is still there. */
  hasPlace: boolean;
  /** The entry its folder was deleted with. */
  folderEntry: string | null;
}

export interface Restored {
  tree: Tree;
  /** Of the host or folder in it. */
  id: string;
  /** It is in the folder it was in. */
  inPlace: boolean;
}

export const api = {
  scanPlan: (range: string, ports: string) => invoke<ScanPlan>("scan_plan", { range, ports }),
  /** False when it was stopped. */
  ipScan: (range: string, ports: string, onNews: (news: ScanNews) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => {
      const channel = new Channel<ScanNews>();
      channel.onmessage = onNews;
      return invoke<boolean>("ip_scan", { range, ports, transferId, onNews: channel });
    }),
  scanAdd: (folder: { folder: string } | { new: string }, hosts: { address: string; name: string; target: PortTarget; port: number }[]) => invoke<{ tree: Tree; added: number; folder: string }>("scan_add", { folder, hosts }),
  virtualLogins: (source: VirtualSource, address: string) => invoke<VirtualLogins>("virtual_logins", { source, address }),
  virtualFetch: (request: VirtualRequest, onProgress: (p: VirtualProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => {
      const channel = new Channel<VirtualProgress>();
      channel.onmessage = onProgress;
      return invoke<VirtualInventory>("virtual_fetch", { request, transferId, onProgress: channel });
    }),
  /** Read the cluster `name` of the Datacenter Manager inventory `id` itself. */
  virtualCluster: (id: string, name: string, request: VirtualRequest, onProgress: (p: VirtualProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => {
      const channel = new Channel<VirtualProgress>();
      channel.onmessage = onProgress;
      return invoke<VirtualInventory>("virtual_cluster", { id, name, request, transferId, onProgress: channel });
    }),
  virtualApply: (id: string, selection: VirtualSelection) => invoke<{ tree: Tree; added: number; updated: number }>("virtual_apply", { id, selection }),
  vaultStatus: () => invoke<VaultStatus>("vault_status"),
  vaultCreate: (password: string) => invoke<VaultStatus>("vault_create", { password }),
  vaultUnlock: (password: string) => invoke<VaultStatus>("vault_unlock", { password }),
  /** Somebody works in the app, also in an embedded Windows RDP session or web page. */
  appInUse: () => invoke<boolean>("app_in_use"),
  vaultAcceptChanges: () => invoke<VaultStatus>("vault_accept_changes"),
  betaNotice: () => invoke<BetaNotice | null>("beta_notice"),
  betaNoticeSeen: () => invoke<void>("beta_notice_seen"),
  vaultEncryptHosts: () => invoke<VaultStatus>("vault_encrypt_hosts"),
  /** `keepSessions`: they go on behind the lock screen, else they are closed. */
  vaultLock: (keepSessions: boolean) => invoke<VaultStatus>("vault_lock", { keepSessions }),
  /** The vault is open again: show the windows that web pages have opened. */
  vaultUncover: () => invoke<void>("vault_uncover"),
  vaultCreatePasswordless: () => invoke<VaultStatus>("vault_create_passwordless"),
  vaultUnlockPasswordless: () => invoke<VaultStatus>("vault_unlock_passwordless"),
  vaultRemovePassword: (password: string) => invoke<VaultStatus>("vault_remove_password", { password }),
  vaultSetPassword: (password: string) => invoke<VaultStatus>("vault_set_password", { password }),
  /** Copy a code the page shows like a password: not in the clipboard history, gone after 30 s. */
  secretCopy: (text: string) => invoke<void>("secret_copy", { text }),
  vaultRecoveryCreate: (password: string) => invoke<string>("vault_recovery_create", { password }),
  helloSupport: () => invoke<HelloSupport>("hello_support"),
  helloEnable: (password: string, level: HelloLevel) => invoke<VaultStatus>("hello_enable", { password, level }),
  helloLevel: (password: string, level: HelloLevel) => invoke<VaultStatus>("hello_level", { password, level }),
  helloDisable: () => invoke<VaultStatus>("hello_disable"),
  helloUnlock: () => invoke<VaultStatus>("hello_unlock"),
  vaultRecover: (code: string, newPassword: string) => invoke<VaultStatus>("vault_recover", { code, newPassword }),
  vaultReset: (confirm: string) => invoke<{ backup: string; status: VaultStatus }>("vault_reset", { confirm }),

  /** Lists of the team as known on this computer. */
  teamState: () => invoke<TeamState>("team_state"),
  /** Look for newer versions of all lists; a list that fails says why in `problem`. */
  teamRefresh: () => invoke<TeamState>("team_refresh"),
  /** Found a list with copies of these personal folders and hosts. */
  teamCreate: (name: string, myName: string, to: TeamPlace, nodes: string[]) => invoke<TeamState>("team_create", { name, myName, to, nodes }),
  /** Write an invitation; returns the code that opens it. */
  teamInvite: (id: string, path: string) => invoke<string>("team_invite", { id, path }),
  teamInviteOpen: (path: string, code: string) =>
    invoke<TeamFound>("team_invite_open", { path, code }),
  teamJoin: (path: string, code: string, folder: string | null, login: TeamStoreLogin | null) => invoke<TeamState>("team_join", { path, code, folder, login }),
  /** Write a spare key and make it an administrator called `name`; the code opens the file. */
  teamSpareMake: (list: string, path: string, name: string) => invoke<{ code: string; state: TeamState }>("team_spare_make", { list, path, name }),
  teamSpareOpen: (path: string, code: string) => invoke<TeamFound>("team_spare_open", { path, code }),
  /** Become administrator with a spare key. `to` null = where the list on this computer is. */
  teamSpareUse: (path: string, code: string, to: TeamPlace | null, myName: string) => invoke<TeamState>("team_spare_use", { path, code, to, myName }),
  /** The list is somewhere else, or the login at its server has changed. */
  teamMove: (id: string, to: TeamPlace) => invoke<TeamState>("team_move", { id, to }),
  /** Forget a list on this computer. */
  teamLeave: (id: string) => invoke<TeamState>("team_leave", { id }),
  teamHostGet: (id: string) => invoke<TeamHost>("team_host_get", { id }),
  /** `password` null keeps the stored one. */
  teamSetLogin: (id: string, username: string, password: string | null, keyPath: string | null) =>
    invoke<TeamState>("team_set_login", { id, username, password, keyPath }),
  teamClearLogin: (id: string) => invoke<TeamState>("team_clear_login", { id }),
  /** Use the stored login at the address the host has now. */
  teamAcceptAddress: (id: string) => invoke<void>("team_accept_address", { id }),
  /** Personal look of a team host or folder; an empty colour removes it. */
  teamSetPrefs: (id: string, prefs: { favorite?: boolean; color?: string; expanded?: boolean }) => invoke<TeamState>("team_set_prefs", { id, ...prefs }),
  /** A folder or host of a list; without an id an empty one in `parent`. */
  teamNodeGet: (list: string, id: string | null, parent: string | null, isFolder: boolean) => invoke<TeamNodeDetail>("team_node_get", { list, id, parent, isFolder }),
  /** Save it, or with a note propose it to the administrators. */
  teamNodeSave: (args: { list: string; id: string | null; parent: string | null; isFolder: boolean; before: TeamNode | null; form: TeamNodeInput; note: string | null }) =>
    invoke<{ id: string; state: TeamState }>("team_node_save", args),
  /** Delete nodes with everything in them; `hosts` = how many the person was told. */
  teamNodesDelete: (list: string, ids: string[], hosts: number, note: string | null) => invoke<TeamState>("team_nodes_delete", { list, ids, hosts, note }),
  teamNodesMove: (list: string, ids: string[], parent: string, before: string | null) => invoke<TeamState>("team_nodes_move", { list, ids, parent, before }),
  /** Copy personal folders and hosts into a list. */
  teamCopyIn: (list: string, parent: string | null, nodes: string[]) => invoke<TeamState>("team_copy_in", { list, parent, nodes }),
  teamDetails: (list: string) => invoke<TeamDetails>("team_details", { list }),
  teamRestore: (list: string, id: string) => invoke<TeamState>("team_restore", { list, id }),
  teamHistory: (list: string) => invoke<TeamPast[]>("team_history", { list }),
  teamGoBack: (list: string, revision: string) => invoke<TeamState>("team_go_back", { list, revision }),
  /** `other`: take the version that is not in the list. */
  teamSettle: (list: string, id: string, other: boolean) => invoke<TeamState>("team_settle", { list, id, other }),
  /** `groups`: of shared logins, for somebody who asks to join. */
  teamAnswer: (list: string, request: string, accept: boolean, groups: string[]) => invoke<TeamState>("team_answer", { list, request, accept, groups }),
  teamSetAdmin: (list: string, key: string, admin: boolean) => invoke<TeamState>("team_set_admin", { list, key, admin }),
  teamMemberRemove: (list: string, key: string) => invoke<TeamState>("team_member_remove", { list, key }),
  teamSettings: (list: string, name: string, proposals: boolean, offlineDays: number, usageLog: boolean) =>
    invoke<TeamState>("team_settings", { list, name, proposals, offlineDays, usageLog }),
  /** Add a group of shared logins (`id` null) or rename it. */
  teamGroupSave: (list: string, id: string | null, name: string) => invoke<TeamState>("team_group_save", { list, id, name }),
  teamGroupDelete: (list: string, id: string) => invoke<TeamState>("team_group_delete", { list, id }),
  teamPersonGroups: (list: string, key: string, groups: string[]) => invoke<TeamState>("team_person_groups", { list, key, groups }),
  /** `password` null keeps the one that is stored. */
  teamSharedSave: (list: string, input: { id: string | null; group: string; name: string; username: string; password: string | null }) => invoke<TeamState>("team_shared_save", { list, input }),
  teamSharedDelete: (list: string, id: string) => invoke<TeamState>("team_shared_delete", { list, id }),
  /** Make the keys of the shared passwords fit the groups again. */
  teamRelock: (list: string) => invoke<TeamState>("team_relock", { list }),
  teamUsage: (list: string, days: number) => invoke<TeamUsage>("team_usage", { list, days }),
  /** Ask the administrators to confirm this person. */
  teamAskJoin: (list: string, myName: string) => invoke<TeamState>("team_ask_join", { list, myName }),
  /** Script for the SFTP server that gives everybody the access of their role. */
  teamServerScript: (folder: string, admins: string, members: string) => invoke<string>("team_server_script", { folder, admins, members }),

  treeLoad: () => invoke<Tree>("tree_load"),
  addFolder: (parent: string | null, name: string) =>
    invoke<Tree>("tree_add_folder", { parent, name }),
  nodeGet: (id: string) => invoke<NodeDetail>("node_get", { id }),
  nodeTemplate: (parent: string | null, isFolder: boolean) => invoke<NodeDetail>("node_template", { parent, isFolder }),
  nodeCreate: (parent: string | null, isFolder: boolean, input: NodeInput) =>
    invoke<{ id: string; tree: Tree }>("node_create", { parent, isFolder, input }),
  nodeUpdate: (id: string, input: NodeInput) => invoke<Tree>("node_update", { id, input }),
  /** Count what a change to several hosts would do; nothing is saved. */
  bulkPreview: (ids: string[], change: BulkChange) => invoke<BulkSummary>("bulk_preview", { ids, change }),
  bulkEdit: (ids: string[], change: BulkChange) => invoke<{ tree: Tree; summary: BulkSummary }>("bulk_edit", { ids, change }),
  bulkRunPlan: (ids: string[]) => invoke<PlannedHost[]>("bulk_run_plan", { ids }),
  /** Ends when every host is finished. */
  bulkRunStart: (hosts: ConfirmedHost[], parallel: number, timeoutSecs: number, onEvent: (event: BulkRunEvent) => void) => {
    const channel = new Channel<BulkRunEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("bulk_run_start", { hosts, parallel, timeoutSecs, onEvent: channel });
  },
  bulkRunStop: () => invoke<void>("bulk_run_stop"),
  bulkRunSave: (path: string, content: string) => invoke<void>("bulk_run_save", { path, content }),
  netReadCommands: () => invoke<NetCommands[]>("net_read_commands"),
  /** Read the tables of devices; ends when every device is finished. `bulkRunStop` stops it. */
  netReadStart: (devices: ConfirmedDevice<NetKind>[], scope: NetScope, parallel: number, onEvent: (event: NetReadEvent) => void) => {
    const channel = new Channel<NetReadEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("net_read_start", { devices, scope, parallel, onEvent: channel });
  },
  /** Read and store configurations; ends when every device is finished. `bulkRunStop` stops it. */
  configDailyGet: () => invoke<DailyBackup>("config_daily_get"),
  configDailySet: (enabled: boolean, marks: Readonly<Record<string, boolean>>) => invoke<DailyBackup>("config_daily_set", { enabled, marks }),
  configDailySeen: () => invoke<DailyBackup>("config_daily_seen"),
  /** Read and store configurations. `byHand`: somebody is there, so the key of a new host may be trusted; else it is the daily run. */
  configDailyStart: (devices: { id: string; kind: ConfigKind }[], parallel: number, byHand: boolean, onEvent: (event: ConfigBackupEvent) => void) => {
    const channel = new Channel<ConfigBackupEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("config_daily_start", { devices, parallel, byHand, onEvent: channel });
  },
  /** `rest`: the daily run does not start by itself again today. */
  configDailyStop: (rest: boolean) => invoke<void>("config_daily_stop", { rest }),
  /** The newest first. */
  configBackupList: () => invoke<ConfigVersion[]>("config_backup_list"),
  configBackupText: (id: string) => invoke<string>("config_backup_text", { id }),
  configBackupDiff: (old: string, now: string) => invoke<ConfigDiff>("config_backup_diff", { old, new: now }),
  configBackupDelete: (ids: string[]) => invoke<void>("config_backup_delete", { ids }),
  /** Look into the newest stored configuration of every device; nothing connects. */
  configSearch: (text: string) => invoke<ConfigFound[]>("config_search", { text }),
  configAudit: () => invoke<ConfigAudit>("config_audit"),
  auditRules: () => invoke<{ builtIn: AuditRule[]; rules: AuditRules }>("audit_rules_get"),
  auditRulesSave: (rules: AuditRules) => invoke<void>("audit_rules_save", { rules }),
  /** The kind each device was read as the last time. */
  deviceKinds: () => invoke<Record<string, ConfigKind>>("device_kinds"),
  /** Read devices; ends when every one is finished and gives the check. `bulkRunStop` stops it. */
  deviceReadStart: (purpose: ReadPurpose, devices: ConfirmedDevice[], parallel: number, onEvent: (event: ReadEvent) => void) => {
    const channel = new Channel<ReadEvent>();
    channel.onmessage = onEvent;
    return invoke<string | null>("device_read_start", { purpose, devices, parallel, onEvent: channel });
  },
  /** The newest first. */
  deviceCheckList: () => invoke<DeviceCheck[]>("device_check_list"),
  deviceCheckCompare: (id: string) => invoke<ComparedDevice[]>("device_check_compare", { id }),
  deviceCheckOutput: (id: string, node: string) => invoke<{ before: DeviceAnswer[]; after: DeviceAnswer[] }>("device_check_output", { id, node }),
  deviceCheckDelete: (id: string) => invoke<void>("device_check_delete", { id }),
  inventoryList: () => invoke<InventoryDevice[]>("inventory_list"),
  inventoryOutput: (node: string) => invoke<DeviceAnswer[]>("inventory_output", { node }),
  inventoryDelete: (nodes: string[]) => invoke<void>("inventory_delete", { nodes }),
  /** The command as Rust makes it; nothing is sent. */
  firewallQueryCommand: (kind: FirewallKind, query: PolicyQuery) => invoke<string>("firewall_query_command", { kind, query }),
  /** `command` is the one that was shown; Rust sends no other. */
  firewallQueryRun: (firewall: FirewallTarget, kind: FirewallKind, query: PolicyQuery, command: string) => invoke<QueryResult>("firewall_query_run", { firewall, kind, query, command }),
  /** Stops a question or a capture. */
  firewallStop: () => invoke<void>("firewall_stop"),
  captureCommand: (request: CaptureRequest) => invoke<string>("capture_command", { request }),
  captureRun: (firewall: FirewallTarget, request: CaptureRequest, seconds: number, command: string, onPackets: (count: number) => void) => {
    const channel = new Channel<number>();
    channel.onmessage = onPackets;
    return invoke<CaptureResult>("capture_run", { firewall, request, seconds, command, onPackets: channel });
  },
  captureSave: (id: string, path: string) => invoke<void>("capture_save", { id, path }),
  /** Open the saved file with the program for it. */
  captureOpen: (id: string) => invoke<void>("capture_open", { id }),
  captureClear: () => invoke<void>("capture_clear"),
  /** Take the last change to several hosts back; what was edited since then stays. */
  bulkUndo: () => invoke<{ tree: Tree; restored: number }>("bulk_undo"),
  /** Own or inherited password of a connection (`null` = none). Show briefly, never store. */
  revealNodePassword: (id: string) => invoke<RevealedPassword | null>("reveal_node_password", { id }),
  /** Copy the password to the clipboard in Rust (cleared after 30 s); returns "inherited" or `null` = none. */
  copyNodePassword: (id: string) => invoke<boolean | null>("copy_node_password", { id }),
  defaultsGet: () => invoke<Settings>("defaults_get"),
  defaultsSet: (settings: Settings) => invoke<Tree>("defaults_set", { settings }),
  domainCredentials: () => invoke<DomainCredential[]>("domain_credentials_list"),
  /** `id` null adds an entry; `password` null keeps the stored one. */
  domainCredentialSave: (input: { id: string | null; names: string[]; username: string; password: string | null }) =>
    invoke<DomainCredential[]>("domain_credential_save", { input }),
  domainCredentialDelete: (id: string) => invoke<DomainCredential[]>("domain_credential_delete", { id }),
  deviceLogins: () => invoke<DeviceList>("device_logins_list"),
  /** `id` null adds an entry; `password` null keeps the stored one. */
  deviceLoginSave: (input: Omit<DeviceLogin, "id" | "ip" | "host"> & { id: string | null; ip: string; host: string; password: string | null }) =>
    invoke<DeviceList>("device_login_save", { input }),
  deviceLoginsDelete: (ids: string[]) => invoke<DeviceList>("device_logins_delete", { ids }),
  /** To the clipboard for 30 s; the password does not come here. */
  deviceLoginCopyPassword: (id: string) => invoke<void>("device_login_copy_password", { id }),
  deviceImportRead: (path: string, sheet: string | null) => invoke<DeviceFile>("device_import_read", { path, sheet }),
  deviceImportPreview: (request: DeviceImportRequest) => invoke<DeviceImportPreview>("device_import_preview", { request }),
  deviceImportApply: (request: DeviceImportRequest, removeMissing: boolean) => invoke<DeviceImported>("device_import_apply", { request, removeMissing }),
  /** Default password for hosts without one (`null` removes it). */
  defaultsSetPassword: (password: string | null) => invoke<Tree>("defaults_set_password", { password }),
  /** Hosts and folders that store the present default login and would keep it. Saves nothing. */
  defaultsLoginCarriers: (login: DefaultLogin) => invoke<LoginCarrier[]>("defaults_login_carriers", { login }),
  /** Save the default login, for the hosts and folders in `update` too. */
  defaultsLoginSave: (login: DefaultLogin, update: string[]) => invoke<{ tree: Tree; updated: number }>("defaults_login_save", { login, update }),
  rename: (id: string, name: string) => invoke<Tree>("tree_rename", { id, name }),
  move: (id: string, parent: string | null, index: number | null) =>
    invoke<Tree>("tree_move", { id, parent, index }),
  /** `deleted` is the entry for `deletedRestore`. */
  remove: (id: string) => invoke<{ tree: Tree; deleted: string }>("tree_remove", { id }),
  deletedList: () => invoke<DeletedNode[]>("deleted_list"),
  deletedRestore: (id: string) => invoke<Restored>("deleted_restore", { id }),
  /** Delete for good. */
  deletedForget: (ids: string[]) => invoke<void>("deleted_forget", { ids }),
  duplicate: (id: string) => invoke<{ tree: Tree; id: string }>("tree_duplicate", { id }),
  setExpanded: (ids: string[], expanded: boolean) => invoke<void>("tree_set_expanded", { ids, expanded }),
  /** Store what was typed at the connect prompt as the node's own login. */
  nodeSetLogin: (id: string, login: TypedLogin) => invoke<Tree>("node_set_login", { id, login }),
  setFavorite: (id: string, favorite: boolean) => invoke<Tree>("node_set_favorite", { id, favorite }),
  /** `"inherit"` = the colour of the folder, `{ value: null }` = none. */
  /** Resolves to null when the host already opens that way. */
  /** Null when NLA is off for this host already. */
  setWithoutNla: (id: string) => invoke<Tree | null>("node_set_without_nla", { id }),
  setRdpMode: (id: string, mode: RdpMode) => invoke<Tree | null>("node_set_rdp_mode", { id, mode }),
  setDeviceKind: (id: string, kind: Inh<string | null>) => invoke<Tree>("node_set_device_kind", { id, kind }),
  setManagement: (id: string, management: Inh<string | null>) => invoke<Tree>("node_set_management", { id, management }),
  setColor: (id: string, color: Inh<string | null>) => invoke<Tree>("node_set_color", { id, color }),
  /** Replace the tags of the node itself. */
  setTags: (id: string, tags: string[]) => invoke<Tree>("node_set_tags", { id, tags }),
  smartFolderList: () => invoke<SmartFolder[]>("smart_folder_list"),
  smartFolderSave: (folder: SmartFolder) => invoke<SmartFolder[]>("smart_folder_save", { folder }),
  smartFolderDelete: (id: string) => invoke<SmartFolder[]>("smart_folder_delete", { id }),
  workspaceList: () => invoke<Workspace[]>("workspace_list"),
  workspaceSave: (workspace: Workspace) => invoke<Workspace[]>("workspace_save", { workspace }),
  workspaceDelete: (id: string) => invoke<Workspace[]>("workspace_delete", { id }),
  toolList: () => invoke<ExternalTool[]>("tool_list"),
  templateList: () => invoke<ConfigTemplate[]>("template_list"),
  templateSave: (template: ConfigTemplate) => invoke<ConfigTemplate[]>("template_save", { template }),
  templateDelete: (id: string) => invoke<ConfigTemplate[]>("template_delete", { id }),
  templateReadTable: (path: string, sheet: string | null) => invoke<TableFile>("template_read_table", { path, sheet }),
  /** One new `.txt` file each; returns the names as written. */
  templateSaveFiles: (folder: string, files: { name: string; text: string }[]) => invoke<string[]>("template_save_files", { folder, files }),
  /** Ask these hosts again and again until `monitorStop`. */
  monitorStart: (hosts: { id: string; protocol: Protocol; host: string; port: number | null }[], everySecs: number, packet: MonitorPacket, onSample: (sample: MonitorSample) => void) => {
    const channel = new Channel<MonitorSample>();
    channel.onmessage = onSample;
    return invoke<void>("monitor_start", { hosts, everySecs, packet, onSample: channel });
  },
  /** Null = all. */
  monitorStop: (ids: string[] | null) => invoke<void>("monitor_stop", { ids }),
  /** Trace the way to a host; a new trace ends the one before. */
  traceStart: (protocol: Protocol, host: string, onNews: (news: TraceNews) => void) => {
    const channel = new Channel<TraceNews>();
    channel.onmessage = onNews;
    return invoke<void>("trace_start", { protocol, host, onNews: channel });
  },
  traceStop: () => invoke<void>("trace_stop"),
  tftpFolder: (folder: string) => invoke<SharedFolder>("tftp_folder", { folder }),
  tftpStart: (folder: string, device: string, minutes: number, onEvent: (event: TftpEvent) => void) => {
    const channel = new Channel<TftpEvent>();
    channel.onmessage = onEvent;
    return invoke<TftpServer>("tftp_start", { folder, device, minutes, onEvent: channel });
  },
  /** `now` cuts running transfers off, else they are finished first. */
  tftpStop: (now: boolean) => invoke<void>("tftp_stop", { now }),
  tunnelList: () => invoke<Tunnel[]>("tunnel_list"),
  tunnelSave: (tunnel: Tunnel) => invoke<Tunnel[]>("tunnel_save", { tunnel }),
  /** Closes it too. */
  tunnelDelete: (id: string) => invoke<Tunnel[]>("tunnel_delete", { id }),
  /** Resolves once the port can be used. */
  tunnelOpen: (id: string, login: TypedLogin | null, onEvent: (event: TunnelEvent) => void) => {
    const channel = new Channel<TunnelEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("tunnel_open", { id, login, onEvent: channel });
  },
  tunnelClose: (id: string) => invoke<void>("tunnel_close", { id }),
  toolSave: (tool: ExternalTool) => invoke<ExternalTool[]>("tool_save", { tool }),
  toolDelete: (id: string) => invoke<ExternalTool[]>("tool_delete", { id }),
  toolRun: (id: string, target: Target) => invoke<void>("tool_run", { id, target }),
  recentList: () => invoke<RecentEntry[]>("recent_list"),
  recentRecord: (id: string) => invoke<RecentEntry[]>("recent_record", { id }),
  /** Write a UI error to the app log. */
  logFrontendError: (kind: string, message: string, stack: string | null) => invoke<void>("log_frontend_error", { kind, message, stack }),
  /** Last ~100 lines of the app log, without sensitive values. */
  logTail: () => invoke<string>("log_tail"),
  logOpenFolder: () => invoke<void>("log_open_folder"),
  appInfo: () => invoke<AppInfo>("app_info"),
  checkForUpdates: (manual: boolean) => invoke<UpdateCheckResult>("check_for_updates", { manual }),
  /** Ends when the new version is downloaded, checked and ready; the app stays usable. */
  selfUpdateDownload: (version: string, onProgress: (share: number) => void) => {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke<SelfOutcome>("self_update_download", { version, onProgress: channel });
  },
  /** Closes the app when it succeeds. */
  selfUpdateInstall: () => invoke<SelfOutcome>("self_update_install"),
  /** This version works: remove what its update left behind. */
  selfUpdateCleanup: () => invoke<void>("self_update_cleanup"),
  /** Ends when the package is downloaded; the app stays usable. */
  storeUpdateDownload: (onProgress: (share: number) => void) => {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke<StoreOutcome>("store_update_download", { onProgress: channel });
  },
  /** Windows closes the app during this. */
  storeUpdateInstall: () => invoke<StoreOutcome>("store_update_install"),
  storeUpdatePage: () => invoke<void>("store_update_page"),
  dismissUpdate: (version: string) => invoke<void>("update_dismiss", { version }),
  /** Opens the default browser; refused for anything but the GitHub pages of this project and its developer. */
  openProjectLink: (url: string) => invoke<void>("update_open_link", { url }),
  /**
   * Check many hosts side by side; `onStatus` gets each one as soon as it is known.
   * `fresh`: also ask in networks that did not answer lately. Refused while locked.
   */
  probeBatch: (ids: string[], fresh: boolean, onStatus: (status: HostStatus) => void) => {
    const channel = new Channel<HostStatus>();
    channel.onmessage = onStatus;
    return invoke<void>("probe_nodes_batch", { ids, fresh, onStatus: channel });
  },
  /** End all running host checks. */
  probeStop: () => invoke<void>("probe_stop"),
  /** TCP connect time of any host and port (footer latency); `null` port = protocol default. */
  probeEndpoint: (protocol: Protocol, host: string, port: number | null) =>
    invoke<{ online: boolean; latencyMs: number | null }>("probe_endpoint", { protocol, host, port }),
  /** Network adapter that leads to a host (footer); asks the routing table only. */
  networkWay: (protocol: Protocol, host: string) => invoke<NetworkWay>("network_way", { protocol, host }),
  /** Test TCP ports of a host; `ports` as typed ("22, 80"). */
  portTest: (host: string, ports: string) => invoke<PortResult[]>("port_test", { host, ports }),
  /** Open a share ("" = all shares) of a host in File Explorer, with its stored login or `creds`. */
  /** Look which ports of a Windows server answer, and keep its login for the window `id`. */
  windowsServerOpen: (id: string, target: Target, creds: SmbCredentials | null) => invoke<ServerPorts | SmbOpened>("windows_server_open", { id, ...smbTarget(target), oneTimeCreds: creds }),
  windowsServerClose: (id: string) => invoke<void>("windows_server_close", { id }),
  windowsServices: (id: string) => invoke<WindowsService[]>("windows_services", { id }),
  windowsServiceStarts: (id: string, names: string[]) => invoke<ServiceStart[]>("windows_service_starts", { id, names }),
  windowsServiceDetail: (id: string, name: string) => invoke<ServiceDetail>("windows_service_detail", { id, name }),
  /** `agreed`: other services that may be stopped with it. Returns those that did not start again. */
  windowsServiceAct: (id: string, name: string, action: ServiceAction, agreed: string[]) => invoke<string[]>("windows_service_act", { id, name, action, agreed }),
  windowsEvents: (id: string, query: EventQuery) => invoke<EventPage>("windows_events", { id, query }),
  windowsEventsMore: (id: string) => invoke<EventPage>("windows_events_more", { id }),
  /** Texts of `count` events of the last query, from the one at `from` on. */
  windowsEventTexts: (id: string, from: number, count: number) => invoke<(string | null)[]>("windows_event_texts", { id, from, count }),
  smbOpenShare: (target: Target, share: string, creds: SmbCredentials | null) =>
    invoke<SmbOpened>("smb_open_share", { ...smbTarget(target), share, oneTimeCreds: creds }),
  /** Sign in to a host for the copy between two servers; `path` of the answer is `\\\\host`. */
  smbFilesOpen: (target: Target, creds: SmbCredentials | null) => invoke<SmbOpened>("smb_files_open", { ...smbTarget(target), oneTimeCreds: creds }),
  /** Shares of `\\\\host`, or a folder in one of them. */
  smbFilesList: (path: string) => invoke<LocalFolder>("smb_files_list", { path }),
  /** Copy a file between shares; an unfinished copy is deleted. */
  smbFilesCopy: (source: string, targetDir: string, name: string, onProgress: (p: TransferProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => invoke<number>("smb_files_copy", { source, targetDir, name, transferId, onProgress: progressChannel(onProgress) })),
  /** Close the connections made for these copies. */
  smbFilesClose: () => invoke<void>("smb_files_close"),
  /** `kept`: connections with open files, and mapped drives. */
  smbDisconnectHost: (host: string) => invoke<{ closed: number; kept: string[] }>("smb_disconnect_host", { host }),
  getSettings: () => invoke<AppSettings>("get_settings"),
  updateSettings: (settings: AppSettings) => invoke<AppSettings>("update_settings", { settings }),
  lastSessionGet: () => invoke<Layout>("last_session_get"),
  lastSessionSet: (layout: Layout) => invoke<void>("last_session_set", { layout }),
  changePassword: (oldPassword: string, newPassword: string) =>
    invoke<void>("vault_change_password", { oldPassword, newPassword }),

  /** `log`: the tab's own choice about session logging; null = the setting decides. `login`: typed at the prompt, not stored. */
  terminalOpen: (target: Target, cols: number, rows: number, log: boolean | null, login: TypedLogin | null, onEvent: (e: TerminalEvent) => void) => {
    const channel = new Channel<TerminalEvent>();
    channel.onmessage = onEvent;
    return invoke<string>("terminal_open", { target, cols, rows, log, login, docker: target.docker ?? null, onEvent: channel });
  },
  /** Connect the window `id` with the services of a Linux server. */
  linuxServicesOpen: (id: string, target: Target, login: TypedLogin | null) => invoke<void>("linux_services_open", { id, target, login }),
  linuxServicesClose: (id: string) => invoke<void>("linux_services_close", { id }),
  linuxServices: (id: string) => invoke<LinuxService[]>("linux_services", { id }),
  /** Use sudo from now on where the login user has no right. Not tried here. */
  linuxServicesSudo: (id: string, password: string | null) => invoke<void>("linux_services_sudo", { id, password }),
  /** `agreed`: services that the person knows are stopped with it. */
  linuxServiceAct: (id: string, name: string, action: ServiceAction, agreed: string[]) => invoke<void>("linux_service_act", { id, name, action, agreed }),
  /** The newest entries, oldest first. */
  linuxJournal: (id: string, query: JournalQuery) => invoke<JournalEntry[]>("linux_journal", { id, query }),
  /** Connect the Docker window `id`. */
  dockerOpen: (id: string, target: Target, login: TypedLogin | null) => invoke<void>("docker_open", { id, target, login }),
  dockerClose: (id: string) => invoke<void>("docker_close", { id }),
  dockerList: (id: string) => invoke<Container[]>("docker_list", { id }),
  /** Through sudo from now on. `password` null: only where sudo asks for none, else `sudo_password_needed`. */
  dockerSudo: (id: string, password: string | null) => invoke<Container[]>("docker_sudo", { id, password }),
  /** Look whether the log or a shell can be shown; what the tab for it needs. */
  dockerPrepare: (id: string, container: string, shell: boolean) => invoke<DockerTab>("docker_prepare", { id, container, shell }),
  /** Restart a container, or `start` one that does not run. */
  dockerRestart: (id: string, container: string, start: boolean) => invoke<void>("docker_restart", { id, container, start }),
  serialPorts: () => invoke<SerialPort[]>("serial_ports"),
  serialBreak: (sessionId: string) => invoke<void>("serial_break", { sessionId }),
  /** Type the stored password at the prompt the terminal shows. */
  terminalSendPassword: (sessionId: string) => invoke<void>("terminal_send_password", { sessionId }),
  /** Session logging of a running terminal; resolves to the log file while it is on. */
  terminalSetLog: (sessionId: string, enabled: boolean) => invoke<string | null>("terminal_set_log", { sessionId, enabled }),
  /** Session logs in the folder of the settings, newest first. */
  sessionLogList: () => invoke<{ dir: string; files: LogFile[] }>("session_log_list"),
  /** Search the logs `names` in this order; stops the search before it. */
  sessionLogSearch: (names: string[], query: string) => invoke<LogSearch>("session_log_search", { names, query }),
  sessionLogSearchStop: () => invoke<void>("session_log_search_stop"),
  /** `count` lines from line `from` (1 = first), with the hits of `query`. */
  sessionLogRead: (name: string, from: number, count: number, query: string) =>
    invoke<{ total: number; lines: LogLine[] }>("session_log_read", { name, from, count, query }),
  /** The folder with the log `name`, or that of all logs. */
  sessionLogOpenFolder: (name: string | null) => invoke<void>("session_log_open_folder", { name }),
  /** The automatic logs, and those that would be deleted with these settings. */
  sessionLogUsage: (settings: AppSettings) => invoke<LogUsage>("session_log_usage", { settings }),
  webOpen: (target: Target) =>
    invoke<{ mode: "external"; program: string } | { mode: "embedded" }>("web_open", { target }),
  /** Open a web connection in Chrome/Edge, whatever its engine setting says. */
  webOpenExternal: (target: Target) => invoke<string>("web_open_external", { target }),
  /** `agree`: the person lets the login be filled in although somebody could read it; remembered for the address. */
  webEmbedOpen: (target: Target, bounds: WebBounds, login: TypedLogin | null, agree: boolean) => invoke<WebTabOpened>("web_embed_open", { target, bounds, login, agree }),
  webEmbedBounds: (label: string, bounds: WebBounds) => invoke<void>("web_embed_bounds", { label, bounds }),
  /** Leave the areas of open menus to the page (Windows only). */
  webEmbedHoles: (label: string, bounds: WebBounds, holes: WebBounds[], scale: number) => invoke<void>("web_embed_holes", { label, bounds, holes, scale }),
  webEmbedVisible: (label: string, visible: boolean) => invoke<void>("web_embed_visible", { label, visible }),
  webEmbedReload: (label: string) => invoke<void>("web_embed_reload", { label }),
  webEmbedClose: (label: string) => invoke<void>("web_embed_close", { label }),
  importMremotengPreview: (path: string, password: string | null) => invoke<ImportPreview>("import_mremoteng_preview", { path, password }),
  /** `choices`: protocols of the hosts with a port only. */
  importMremoteng: (path: string, password: string | null, folderName: string, choices: PortChoices) =>
    invoke<{ tree: Tree; report: ImportReport }>("import_mremoteng", { path, password, folderName, choices }),
  importCsvPreview: (path: string) => invoke<ImportPreview>("import_csv_preview", { path }),
  importCsvFile: (path: string, choices: PortChoices) => invoke<{ tree: Tree; report: ImportReport }>("import_csv_file", { path, choices }),
  csvTemplateSave: (path: string) => invoke<void>("csv_template_save", { path }),
  /** `folder`: only this folder with its subfolders; null = everything. */
  exportCsvFile: (path: string, includePasswords: boolean, folder: string | null) =>
    invoke<number>("export_csv_file", { path, includePasswords, folder }),
  backupExport: (path: string, password: string, folder: string | null) => invoke<number>("backup_export", { path, password, folder }),
  /** What a restore would do beyond adding hosts. */
  backupLook: (path: string, password: string, settings: boolean) => invoke<BackupNotes>("backup_look", { path, password, settings }),
  /** `settings`: take over the app settings in it too; `lowerSecurity` and `tools` only after the person has seen `backupLook`. `label`: the word for a backup, for the name of the new folder. */
  backupImport: (path: string, password: string, settings: boolean, lowerSecurity: boolean, tools: boolean, label: string) =>
    invoke<{ tree: Tree; report: ImportReport }>("backup_import", { path, password, settings, lowerSecurity, tools, label }),
  autoBackupStatus: () => invoke<AutoBackupStatus>("auto_backup_status"),
  /** Stored encrypted in the vault. */
  autoBackupSetPassword: (password: string) => invoke<void>("auto_backup_set_password", { password }),
  autoBackupNow: (dir: string | null) => invoke<BackupRun>("auto_backup_now", { dir }),
  /** Stop the output of a terminal that moves to another window; its channel gets `held`. */
  terminalHold: (sessionId: string) => invoke<void>("terminal_hold", { sessionId }),
  /** Show a running terminal in this window. */
  terminalAttach: (sessionId: string, onEvent: (e: TerminalEvent) => void) => {
    const channel = new Channel<TerminalEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("terminal_attach", { sessionId, onEvent: channel });
  },
  /** One answer per prompt; null cancels the login. */
  terminalAnswer: (id: string, answers: string[] | null) => invoke<void>("terminal_answer", { id, answers }),
  /** Open an http/https link from a terminal in the default browser. */
  linkOpen: (url: string) => invoke<void>("link_open", { url }),
  commandList: () => invoke<CommandLibrary>("command_list"),
  commandSave: (commands: SavedCommand[]) => invoke<CommandLibrary>("command_save", { commands }),
  commandDelete: (ids: string[]) => invoke<CommandLibrary>("command_delete", { ids }),
  /** Plain text file with the stored commands of a group. */
  commandFileSave: (path: string, group: string) => invoke<number>("command_file_save", { path, group }),
  /** The checked commands of a file under new ids; stores nothing. */
  commandFileRead: (path: string) => invoke<CommandLibrary>("command_file_read", { path }),
  /** No words = back to the built-in ones. */
  commandGroupSave: (group: { name: string; words: string[] }) => invoke<CommandLibrary>("command_group_save", { group }),
  sshAgentKeys: () => invoke<SshAgent[]>("ssh_agent_keys"),
  trustHost: (host: string, port: number, fingerprint: string) =>
    invoke<void>("ssh_trust_host", { host, port, fingerprint }),
  /** Answer to a question of `onNewKeys`. */
  newKeysAnswer: (id: string, trust: boolean) => invoke<void>("new_keys_answer", { id, trust }),
  /** Answer to a question of `useJumpQuestions`; null = cancelled. */
  jumpAnswer: (id: string, answer: JumpAnswer | null) => invoke<void>("jump_answer", { id, answer }),
  /** Move a terminal to a window of its own; resolves once the window shows it. */
  tabWindowOpen: (key: string, title: string, props: WindowTab, handover: Handover, atPointer: boolean) =>
    invoke<void>("tab_window_open", { key, title, props, handover, atPointer }),
  tabWindowUpdate: (key: string, title: string, props: WindowTab) => invoke<void>("tab_window_update", { key, title, props }),
  tabWindowFocus: (key: string) => invoke<void>("tab_window_focus", { key }),
  /** `back`: the main window shows the terminal again and comes to the front. */
  tabWindowClose: (key: string, back: boolean) => invoke<void>("tab_window_close", { key, back }),
  /** What the window of a tab left for the main window. */
  tabWindowTake: (key: string) => invoke<Handover | null>("tab_window_take", { key }),
  /** From the window of a tab: what to show. */
  tabWindowStart: () => invoke<{ key: string; props: WindowTab; handover: Handover | null }>("tab_window_start"),
  /** From the window of a tab: the terminal is drawn, show the window. */
  mainWindowFocus: () => invoke<void>("main_window_focus"),
  tabWindowReady: () => invoke<void>("tab_window_ready"),
  /** From the window of a tab: the main window goes on with the terminal. */
  tabWindowReturn: (handover: Handover | null) => invoke<void>("tab_window_return", { handover }),
  terminalWrite: inOrder<string>((sessionId, data) => invoke<void>("terminal_write", { sessionId, data })),
  terminalResize: (sessionId: string, cols: number, rows: number) =>
    invoke<void>("terminal_resize", { sessionId, cols, rows }),
  sessionClose: (sessionId: string) => invoke<void>("session_close", { sessionId }),

  sftpOpen: (sessionId: string) => invoke<string>("sftp_open", { sessionId }),
  sftpList: (sessionId: string, path: string) => invoke<RemoteEntry[]>("sftp_list", { sessionId, path }),
  sftpRealpath: (sessionId: string, path: string) => invoke<string>("sftp_realpath", { sessionId, path }),
  sftpMkdir: (sessionId: string, path: string) => invoke<void>("sftp_mkdir", { sessionId, path }),
  /** True when the folder was created now, false when it was there; `sftp_exists` when a file has the name. */
  sftpEnsureDir: (sessionId: string, path: string) => invoke<boolean>("sftp_ensure_dir", { sessionId, path }),
  sftpStat: (sessionId: string, path: string) => invoke<PathStat>("sftp_stat", { sessionId, path }),
  localList: (path: string) => invoke<LocalFolder>("local_list", { path }),
  localStat: (path: string) => invoke<PathStat>("local_stat", { path }),
  /** True when the folder was created now. */
  localEnsureDir: (path: string) => invoke<boolean>("local_ensure_dir", { path }),
  /** The downloads folder, else the home folder. */
  localStart: () => invoke<string>("local_start"),
  /** `C:\\`, ...; empty where there are no drives. */
  localDrives: () => invoke<string[]>("local_drives"),
  /** Empty file; fails with `sftp_exists` instead of touching an existing entry. */
  sftpCreateFile: (sessionId: string, path: string) => invoke<void>("sftp_create_file", { sessionId, path }),
  sftpReadText: (sessionId: string, path: string) => invoke<RemoteText>("sftp_read_text_file", { sessionId, path }),
  /** Fails with `file_modified` when the server no longer has version `expected`; null overwrites. */
  sftpWriteText: (sessionId: string, path: string, content: string, lineEnding: LineEnding, expected: string | null) =>
    invoke<SavedText>("sftp_write_text_file", { sessionId, path, content, lineEnding, expected }),
  /** As root through sudo. `password` null: only where sudo asks for none, else `sudo_password_needed`. */
  sftpSudoWriteText: (sessionId: string, path: string, content: string, lineEnding: LineEnding, expected: string | null, password: string | null) =>
    invoke<SavedText>("sftp_sudo_write_text_file", { sessionId, path, content, lineEnding, expected, password }),
  sftpRename: (sessionId: string, from: string, to: string) =>
    invoke<void>("sftp_rename", { sessionId, from, to }),
  sftpRemove: (sessionId: string, path: string, isDir: boolean) =>
    invoke<void>("sftp_remove", { sessionId, path, isDir }),
  /** Hold back a transfer of the queue, or let it go on. */
  sftpPause: (job: string, paused: boolean) => invoke<void>("sftp_pause", { job, paused }),
  /** Forget a transfer and delete what it left unfinished; `sessionId` leads to the server written to. */
  sftpEndJob: (job: string, sessionId: string | null) => invoke<void>("sftp_end_job", { job, sessionId }),
  /** KB per second for all transfers together; 0 = no limit. */
  sftpSpeedLimit: (kb: number) => invoke<void>("sftp_speed_limit", { kb }),
  /** The folder the terminal is in; null where it cannot be told. */
  sftpTerminalDir: (sessionId: string) => invoke<string | null>("sftp_terminal_dir", { sessionId }),
  sftpAccess: (sessionId: string, paths: string[]) => invoke<AccessInfo>("sftp_access", { sessionId, paths }),
  /** With the rights of the login; `onProgress` counts files. */
  sftpSetAccess: (sessionId: string, paths: string[], change: AccessChange, onProgress: (p: TransferProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => invoke<AccessResult>("sftp_set_access", { sessionId, paths, change, transferId, onProgress: progressChannel(onProgress) })),
  sftpSudoSetAccess: (sessionId: string, paths: string[], change: AccessChange, password: string | null) =>
    invoke<void>("sftp_sudo_set_access", { sessionId, paths, change, password }),
  /** SHA-256 of a file; without a session it is one of this computer. */
  sftpHash: (sessionId: string | null, path: string, signal: AbortSignal) => cancellable(signal, (transferId) => invoke<string>("sftp_hash", { sessionId, path, transferId })),
  sftpDownload: (sessionId: string, remote: string, local: string, file: QueuedFile, onProgress: (p: TransferProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => invoke<number>("sftp_download", { sessionId, remote, local, file, transferId, onProgress: progressChannel(onProgress) })),
  /** Copy a file of one server into a folder of another one, without storing it on this computer. */
  sftpCopy: (sessionId: string, source: string, targetSessionId: string, targetDir: string, name: string, file: QueuedFile, onProgress: (p: TransferProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => invoke<number>("sftp_copy", { sessionId, source, targetSessionId, targetDir, name, file, transferId, onProgress: progressChannel(onProgress) })),
  sftpUpload: (sessionId: string, local: string, remoteDir: string, file: QueuedFile, onProgress: (p: TransferProgress) => void, signal: AbortSignal) =>
    cancellable(signal, (transferId) => invoke<number>("sftp_upload", { sessionId, local, remoteDir, file, transferId, onProgress: progressChannel(onProgress) })),
  /** Upload a browser `File` (HTML5 drop) in chunks over a raw-body IPC call. */
  sftpUploadFile: (sessionId: string, file: File, remoteDir: string, queued: QueuedFile, offsets: Map<string, number>, onProgress: (p: TransferProgress) => void, signal: AbortSignal) =>
    cancellable(signal, async (transferId) => {
      const CHUNK = 1024 * 1024;
      let offset = offsets.get(queued.part) ?? 0;
      let resumed = offset > 0;
      // The size is known before the first chunk has arrived, which can take a while.
      onProgress({ transferred: offset, total: file.size });
      do {
        const data = new Uint8Array(await file.slice(offset, offset + CHUNK).arrayBuffer());
        const headers = {
          "x-session": encodeURIComponent(sessionId),
          "x-dir": encodeURIComponent(remoteDir),
          "x-name": encodeURIComponent(file.name),
          "x-transfer": transferId,
          "x-job": encodeURIComponent(queued.job),
          "x-part": encodeURIComponent(queued.part),
          "x-offset": String(offset),
        };
        try {
          await invoke<void>("sftp_write_chunk", data, { headers });
          offset += data.byteLength;
        } catch (err) {
          // The server has lost something: once more from the start.
          if (!resumed || errorCode(err) !== "part_changed") throw err;
          offset = 0;
        }
        resumed &&= offset > 0;
        offsets.set(queued.part, offset);
        onProgress({ transferred: offset, total: file.size });
      } while (offset < file.size);
      offsets.delete(queued.part);
      return offset;
    }),
};

export function joinRemote(dir: string, name: string): string {
  return dir.endsWith("/") ? `${dir}${name}` : `${dir}/${name}`;
}

export function parentRemote(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  const idx = trimmed.lastIndexOf("/");
  return idx <= 0 ? "/" : trimmed.slice(0, idx);
}

const ERROR_TEXT: Record<string, string> = {
  wrong_password: "error.wrong_password",
  vault_closed: "error.vault_closed",
  hello_unavailable: "error.hello_unavailable",
  hello_no_tpm: "error.hello_no_tpm",
  hello_locked: "error.hello_locked",
  hello_unstable: "error.hello_unstable",
  hello_busy: "error.hello_busy",
  hello_needs_password: "hello.needs_password",
  hello_not_ready: "error.hello_not_ready",
  hello_broken: "hello.reason.broken",
  hello_failed: "error.hello_failed",
  session_not_found: "error.session_not_found",
  host_key_unknown: "error.host_key_unknown",
  host_key_changed: "error.host_key_changed",
  host_not_found: "error.host_not_found",
  bad_ip: "error.bad_ip",
  backup_unreadable: "backup.unreadable",
  domain_no_name: "error.domain_no_name",
  domain_bad_name: "error.domain_bad_name",
  domain_no_user: "error.domain_no_user",
  domain_taken: "error.domain_taken",
  master_password_required: "error.master_password_required",
  protected_file: "error.protected_file",
  bad_spreadsheet: "error.bad_spreadsheet",
  device_no_address: "error.device_no_address",
  device_bad_address: "error.device_bad_address",
  device_taken: "error.device_taken",
  file_changed: "error.file_changed",
  bulk_run_busy: "error.bulk_run_busy",
  host_changed: "error.host_changed",
  ssh_login: "error.ssh_login",
  ssh_asks: "error.ssh_asks",
  ssh_key_file: "error.ssh_key_file",
  timed_out: "error.timed_out",
  login_held: "error.login_held",
  firewall_busy: "error.firewall_busy",
  firewall_source: "error.firewall_source",
  firewall_destination: "error.firewall_destination",
  firewall_families: "error.firewall_families",
  firewall_ipv4_only: "error.firewall_ipv4_only",
  firewall_port: "error.firewall_port",
  firewall_interface: "error.firewall_interface",
  firewall_zones: "error.firewall_zones",
  firewall_name: "error.firewall_name",
  firewall_tcp_udp_only: "error.firewall_tcp_udp_only",
  firewall_filter: "error.firewall_filter",
  firewall_count: "error.firewall_count",
  management_address: "error.management_address",
  virtual_login: "error.virtual_login",
  virtual_second_factor: "error.virtual_second_factor",
  virtual_denied: "error.virtual_denied",
  virtual_wrong_server: "error.virtual_wrong_server",
  virtual_other_cluster: "error.virtual_other_cluster",
  virtual_no_folder: "error.virtual_no_folder",
  virtual_unreachable: "error.virtual_unreachable",
  invalid_ports: "error.invalid_ports",
  scan_range: "error.scan_range",
  scan_too_large: "error.scan_too_large",
  scan_no_hosts: "error.scan_no_hosts",
  scan_folder: "error.virtual_no_folder",
  sftp_exists: "error.sftp_exists",
  sftp_denied: "error.sftp_denied",
  part_changed: "error.part_changed",
  unknown_user: "error.unknown_user",
  unknown_group: "error.unknown_group",
  system_folder: "error.system_folder",
  too_many_files: "error.too_many_files",
  invalid_file_name: "error.invalid_file_name",
  disconnected: "error.disconnected",
  file_too_large: "error.file_too_large",
  file_binary: "error.file_binary",
  file_not_regular: "error.file_not_regular",
  file_missing: "error.file_missing",
  file_read_denied: "error.file_read_denied",
  file_write_denied: "error.file_write_denied",
  file_modified: "error.file_modified",
  file_incomplete: "error.file_incomplete",
  folder_not_empty: "error.folder_not_empty",
  copy_same_file: "error.copy_same_file",
  copy_source_lost: "error.copy_source_lost",
  copy_target_lost: "error.copy_target_lost",
  copy_denied: "error.copy_denied",
  copy_read: "error.copy_read",
  copy_write: "error.copy_write",
  sudo_password_needed: "error.sudo_password_needed",
  sudo_wrong_password: "error.sudo_wrong_password",
  sudo_failed: "error.sudo_failed",
  svc_no_systemd: "error.svc_no_systemd",
  svc_denied: "error.svc_denied",
  svc_sudo_denied: "error.svc_sudo_denied",
  svc_protected: "error.svc_protected",
  svc_changed: "error.svc_changed",
  svc_start_failed: "error.svc_start_failed",
  svc_no_journal: "error.svc_no_journal",
  svc_failed: "error.svc_failed",
  docker_missing: "error.docker_missing",
  docker_denied: "error.docker_denied",
  docker_sudo_denied: "error.docker_sudo_denied",
  docker_service_down: "error.docker_service_down",
  docker_gone: "error.docker_gone",
  docker_not_running: "error.docker_not_running",
  docker_no_log: "error.docker_no_log",
  docker_no_shell: "error.docker_no_shell",
  docker_failed: "error.docker_failed",
  win_no_port: "error.win_no_port",
  win_jump: "error.win_jump",
  win_logon: "error.win_logon",
  win_account: "error.win_account",
  win_denied: "error.win_denied",
  win_blocked: "error.win_blocked",
  win_disabled: "error.win_disabled",
  win_gone: "error.win_gone",
  win_refused: "error.win_refused",
  win_start_failed: "error.win_start_failed",
  win_other: "error.win_other",
  win_slow: "error.win_slow",
  win_dependents: "error.win_dependents",
  win_closed: "error.win_closed",
  smb_bad_host: "error.smb_bad_host",
  smb_bad_share: "error.smb_bad_share",
  smb_off: "error.smb_off",
  smb_not_encrypted: "error.smb_not_encrypted",
  smb_encryption_failed: "error.smb_encryption_failed",
  smb_one_share: "error.smb_one_share",
  smb_not_open: "error.smb_not_open",
  smb_same_file: "error.smb_same_file",
  smb_port_closed: "error.smb_port_closed",
  smb_logon: "error.smb_logon",
  smb_account: "error.smb_account",
  smb_conflict: "error.smb_conflict",
  smb_denied: "error.smb_denied",
  smb_denied_admin: "error.smb_denied_admin",
  smb_not_found: "error.smb_not_found",
  smb_smb1: "error.smb_smb1",
  smb_other: "error.smb_other",
  command_empty: "error.command_empty",
  command_too_long: "error.command_too_long",
  command_control: "error.command_control",
  command_file: "error.command_file",
  command_file_newer: "error.command_file_newer",
  login_cancelled: "error.login_cancelled",
  tool_empty: "error.tool_empty",
  tool_program: "error.tool_program",
  tool_quote: "error.tool_quote",
  tool_password: "error.tool_password",
  tool_unknown: "error.tool_unknown",
  tool_no_value: "error.tool_no_value",
  tool_unsafe: "error.tool_unsafe",
  program_not_found: "error.program_not_found",
  login_expired: "error.login_expired",
  closed_before_login: "error.closed_before_login",
  agent_unavailable: "error.agent_unavailable",
  agent_no_keys: "error.agent_no_keys",
  agent_refused: "error.agent_refused",
  agent_rejected: "error.agent_rejected",
  agent_hung_up: "error.agent_hung_up",
  serial_bad_name: "error.serial_bad_name",
  serial_bad_line: "error.serial_bad_line",
  serial_not_found: "error.serial_not_found",
  serial_busy: "error.serial_busy",
  serial_timeout: "error.serial_timeout",
  serial_failed: "error.serial_failed",
  team_not_a_file: "error.team_not_a_file",
  team_wrong_code: "error.team_wrong_code",
  team_newer: "error.team_newer",
  team_other_admins: "error.team_other_admins",
  team_no_list: "error.team_no_list",
  team_not_admin: "error.team_not_admin",
  team_last_admin: "error.team_last_admin",
  team_store_missing: "error.team_store_missing",
  team_store_denied: "error.team_store_denied",
  team_store_login: "error.team_store_login",
  team_store_key: "error.team_store_key",
  team_store_unreachable: "error.team_store_unreachable",
  team_unusable: "error.team_unusable",
  team_store_in_use: "error.team_store_in_use",
  team_master_password: "error.team_master_password",
  team_refused: "error.team_refused",
  team_changed: "error.team_changed",
  team_gone: "error.team_gone",
  team_server_folder: "error.team_server_folder",
  team_account: "error.team_account",
  team_user_name: "error.team_user_name",
  team_hidden: "error.team_hidden",
  team_no_shared: "error.team_no_shared",
  team_plain: "error.team_plain",
  team_still_used: "error.team_still_used",
  team_domain_user: "error.team_domain_user",
  team_spare_gone: "error.team_spare_gone",
  no_password_prompt: "error.no_password_prompt",
  tftp_port_in_use: "error.tftp_port_in_use",
  tftp_port_denied: "error.tftp_port_denied",
  tftp_no_route: "error.tftp_no_route",
  tftp_running: "error.tftp_running",
  tftp_folder: "error.tftp_folder",
  monitor_full: "error.monitor_full",
  tunnel_host: "error.tunnel_host",
  tunnel_port: "error.tunnel_port",
  tunnel_name: "error.tunnel_name",
  tunnel_too_many: "error.tunnel_too_many",
  tunnel_open: "error.tunnel_open",
  tunnel_port_in_use: "error.tunnel_port_in_use",
  tunnel_port_denied: "error.tunnel_port_denied",
  tunnel_denied: "error.tunnel_denied",
  tunnel_unreachable: "error.tunnel_unreachable",
  jump_missing: "error.jump_missing",
};

/** Errors whose message has details worth showing: path, variable, Windows error code, the server's reason. */
const DETAILED = /^win_(?!no_port|jump|closed|disabled)|^smb_(?!bad_|off$|one_share$|same_file$)|^(closed_before_login|hello_failed|file_incomplete|sudo_failed|docker_failed|svc_failed|serial_failed|copy_read|copy_write|unknown_(user|group)|tool_(password|unknown|no_value|unsafe)|program_not_found)$|^virtual_(wrong_server|unreachable)$|^team_(store_(missing|denied|unreachable)|unusable|account)$/;

/** What the connect prompt has to ask for; null for every other error. */
export function missingLogin(err: unknown): MissingLogin | null {
  if (isAppError(err) && err.code === "device_choice") return { username: err.noUsername ?? false, password: true, choices: err.choices };
  switch (isAppError(err) ? err.code : "") {
    case "login_required":
      return { username: true, password: true };
    case "username_required":
      return { username: true, password: false };
    case "password_required":
      return { username: false, password: true };
    default:
      return null;
  }
}

export function errorText(err: unknown): string {
  if (isAppError(err)) {
    if (err.code === "team_domain") return t("error.team_domain", { domain: err.domain ?? "" });
    if (err.code === "team_first_use") return t("error.team_first_use", { addr: err.newAddress ?? "" });
    if (err.code === "team_address") return t("error.team_address", { old: err.oldAddress ?? "", new: err.newAddress ?? "" });
    if (err.code === "team_no_access") return t("error.team_no_access", { name: err.name ?? "" });
    if (err.code === "ssh_outdated") return t("error.ssh_outdated", { name: err.name ?? "" });
    if (err.code === "team_offline") return t("error.team_offline", { days: err.days ?? 0 });
    if (err.code === "jump_failed") return `${t("error.jump_failed", { name: err.jump ?? "" })}\n${err.cause?.code === "cancelled" ? t("error.login_cancelled") : err.cause ? errorText(err.cause) : err.message}`;
    if (err.code === "jump_denied" || err.code === "jump_unreachable" || err.code === "jump_not_ssh" || err.code === "jump_loop") return t(`error.${err.code}`, { name: err.jump ?? "" });
    const text = ERROR_TEXT[err.code];
    if (!text) return err.message;
    return DETAILED.test(err.code) ? `${t(text)}\n${err.message}` : t(text);
  }
  return typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}

/** `native`: the tab is to be opened with `nativeRdpApi` (Windows RDP control). */
export type DisplayOpened = { kind: "embedded"; sessionId: string } | { kind: "external"; program: string } | { kind: "native" };

/** Why an RDP session failed or ended, grouped from the codes of the server or of Windows. */
export type DisconnectKind =
  | "closed"
  | "signed_out"
  | "by_server"
  | "host_not_found"
  | "timeout"
  | "connect_failed"
  | "closed_early"
  | "not_ready"
  | "redirected"
  | "connection_lost"
  | "login_failed"
  | "login_unclear"
  | "no_domain_controller"
  | "account_locked"
  | "account_disabled"
  | "account_expired"
  | "account_restricted"
  | "password_expired"
  | "not_allowed"
  | "clock_skew"
  | "nla_required"
  | "credentials_refused"
  | "security"
  | "licensing"
  | "out_of_memory"
  | "other";

export type MstscEvent =
  | { type: "connecting" | "connected" | "login_complete" }
  /** `text`: what Windows itself says about the reason, in its language. */
  | { type: "disconnected"; reason: number; kind: DisconnectKind; text: string | null }
  | { type: "fatal_error"; code: number }
  /** Windows asks about the server's certificate in a window of its own. */
  | { type: "certificate_question"; open: boolean }
  | { type: "desktop_size"; width: number; height: number };

/** Where a native RDP tab is drawn: CSS pixels, the page's pixel ratio, and whether it may show. */
export interface NativePlacement {
  bounds: WebBounds;
  scale: number;
  visible: boolean;
}

export interface NativeOpened {
  id: string;
  /** Control class in use, e.g. MsRdpClient9NotSafeForScripting. */
  control: string;
  width: number;
  height: number;
}

function mstscChannel(onEvent: (event: MstscEvent) => void) {
  const channel = new Channel<MstscEvent>();
  channel.onmessage = onEvent;
  return channel;
}

/** Changes to one native window: a menu that closes at once must not leave its hole behind. */
const changeNative = inOrder<() => Promise<unknown>, unknown>((_, change) => change());

/** RDP tabs drawn by the Windows RDP control. `login`: typed at the prompt, used once, not stored. */
export const nativeRdpApi = {
  open: (target: Target, placement: NativePlacement, onEvent: (event: MstscEvent) => void, login: TypedLogin | null) =>
    invoke<NativeOpened>("native_rdp_open", { target, placement, login, onEvent: mstscChannel(onEvent) }),
  /** Close tab `id` and connect again in its place. */
  reconnect: (id: string, target: Target, placement: NativePlacement, onEvent: (event: MstscEvent) => void, login: TypedLogin | null) =>
    invoke<NativeOpened>("native_rdp_reconnect", { id, target, placement, login, onEvent: mstscChannel(onEvent) }),
  /** With `fit`, also ask the server for a desktop of the new size; returns it when asked. */
  resize: (id: string, placement: NativePlacement, fit: boolean) =>
    changeNative(id, () => invoke("native_rdp_resize", { id, placement, fit })) as Promise<[number, number] | null>,
  setVisible: (id: string, visible: boolean, focus: boolean) => changeNative(id, () => invoke("native_rdp_set_visible", { id, visible, focus })),
  /** Areas of open menus that the native window leaves to the page; empty when none is open. */
  setHoles: (id: string, holes: WebBounds[], scale: number) => changeNative(id, () => invoke("native_rdp_set_holes", { id, holes, scale })),
  close: (id: string) => invoke<void>("native_rdp_close", { id }),
};

export type DisplayInput =
  | { type: "move"; x: number; y: number; buttons: number }
  | { type: "button"; x: number; y: number; button: "left" | "middle" | "right"; pressed: boolean; buttons: number }
  | { type: "wheel"; x: number; y: number; delta: number }
  | { type: "key"; scancode: number; extended: boolean; keysym: number; pressed: boolean }
  /** RDP: offer the local clipboard text (read on the Rust side) to the remote. */
  | { type: "clipboardSync"; paste: boolean }
  | { type: "shown"; shown: boolean };

export type RdpTransferDirection = "remoteToLocal" | "localToRemote";

/** Progress of a file copy over the RDP clipboard; bytes count all files of the copy. */
export interface RdpFileTransfer {
  sessionId: string;
  direction: RdpTransferDirection;
  fileName: string;
  /** From 1 to `fileCount`. */
  fileIndex: number;
  fileCount: number;
  bytesTransferred: number;
  totalBytes: number | null;
  /** `offered`: copied on the server, nothing is read yet. */
  state: "offered" | "started" | "progress" | "done" | "failed" | "cancelled";
  /** A finished download is on this computer's clipboard. */
  pasteable: boolean;
}

/** What a session copied can no longer be pasted elsewhere. */
export interface RdpFilesGone {
  sessionId: string;
  state: "gone";
}

export const displayApi = {
  /** `login`: typed at the prompt, used once, not stored. */
  /** `rdpMode`: use this RDP mode for this tab instead of the host's saved one. */
  /** `withoutNla`: chosen by the person after NLA has failed. */
  open: (target: Target, width: number, height: number, onFrame: (data: ArrayBuffer) => void, login: TypedLogin | null, rdpMode?: RdpMode, withoutNla = false) => {
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = onFrame;
    return invoke<DisplayOpened>("display_open", { target, width, height, onFrame: channel, login, rdpMode: rdpMode ?? null, withoutNla });
  },
  /** Open an RDP target in mstsc.exe instead of a tab; returns the program name. */
  openMstsc: (target: Target) => invoke<string>("rdp_open_mstsc", { target }),
  /** Pin the certificate the person accepted. */
  trustCertificate: (host: string, port: number, fingerprint: string) => invoke<void>("rdp_trust_certificate", { host, port, fingerprint }),
  cancelTransfer: (sessionId: string, direction: RdpTransferDirection) => invoke<void>("display_cancel_transfer", { sessionId, direction }),
  /** Download the files copied on the server, for a paste on this computer. */
  fetchFiles: (sessionId: string) => invoke<void>("display_fetch_files", { sessionId }),
  input: inOrder<DisplayInput>((sessionId, event) => invoke<void>("display_input", { sessionId, event })),
};

/**
 * Native yes/no confirmation for destructive actions. `window.confirm` is not
 * reliable inside the WebView (WebKitGTK returns before the user answers).
 */
export function confirmDelete(message: string, okLabel = t("common.delete")): Promise<boolean> {
  return ask(message, { title: "RustRemote", kind: "warning", okLabel, cancelLabel: t("common.cancel") });
}
