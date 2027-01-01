import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, isAppError, confirmDelete, displayApi, DEFAULT_SETTINGS, errorText, type AppSettings, type BetaNotice, type BulkSummary, type Inh, type KeyExchange, type RecentEntry, type Restored, type RemoteText, type RevealedPassword, type Protocol, type RdpMode, type SmartFolder, type SmbCredentials, type CommandLibrary, type ExternalTool, type Layout, type LineEnding, type Target, type Tree, type TreeNode, type SelfOutcome, type StoreOutcome, type UpdateInfo, type VaultStatus, type VirtualSource, type Workspace } from "./api";
import UnlockScreen from "./components/UnlockScreen";
import TreeView, { sumLines } from "./components/TreeView";
import { HostNames } from "./components/TeamChange";
import JumpQuestion, { useJumpQuestions } from "./components/JumpQuestion";
import NewKeys, { useNewKeys } from "./components/NewKeys";
import NodeEditor, { type EditorTarget, type FolderOption } from "./components/NodeEditor";
import BulkEdit, { SelectionPanel } from "./components/BulkEdit";
import SessionLogs from "./components/SessionLogs";
import type { LogOwner } from "./sessionLogs";
import BulkCommand, { type BulkCommandStart } from "./components/BulkCommand";
import ConfigBackup, { type ConfigBackupStart } from "./components/ConfigBackup";
import DeviceCheck from "./components/DeviceCheck";
import Inventory from "./components/Inventory";
import NetWhere, { type NetWhereStart } from "./components/NetWhere";
import { PortPanel, PortWindow } from "./components/PortTable";
import FirewallQuery, { type FirewallQueryStart } from "./components/FirewallQuery";
import PacketCapture from "./components/PacketCapture";
import TerminalView, { type TabStatus, type TerminalHandle } from "./components/TerminalView";
import SftpPanel from "./components/SftpPanel";
import WindowedPane from "./components/WindowedPane";
import FileEditor, { type Draft, type Sudo } from "./components/FileEditor";
import DisplayView from "./components/DisplayView";
import QuickConnect from "./components/QuickConnect";
import CommandPalette, { type PaletteItem } from "./components/CommandPalette";
import ImportDialog from "./components/ImportDialog";
import ContextMenu, { type MenuItem } from "./components/ContextMenu";
import PasswordReveal from "./components/PasswordReveal";
import PortTestDialog from "./components/PortTest";
import IpCalcDialog from "./components/IpCalc";
import PasswordGeneratorDialog from "./components/PasswordGenerator";
import TerminalStatus, { maySend, RollbackDialog } from "./components/TerminalStatus";
import { SmbLoginDialog, SmbShareDialog } from "./components/SmbDialogs";
import { SmartFolderDialog, TagDialog } from "./components/SmartFolderDialogs";
import WorkspaceDialog from "./components/WorkspaceDialog";
import { asksForTrust } from "./components/ServerIdentityPrompt";
import SettingsDialog, { type Section } from "./components/SettingsDialog";
import ThemeMenu from "./components/ThemeMenu";
import { endSplash, setSplashShown, setSplashSound } from "./splash";
import { resolveAdvanced } from "./advanced";
import { CLASSIC, resolveLook } from "./looks";
import { applyAdvanced } from "./useAdvanced";
import { applyLook } from "./useLook";
import { applyTheme, resolveTerminalTheme, resolveTheme, SYSTEM_THEME } from "./themes";
import CopyButton from "./components/CopyButton";
import WebTab from "./components/WebTab";
import Rail from "./components/Rail";
import StartPage from "./components/StartPage";
import WorkspaceButtons from "./components/WorkspaceButtons";
import TabBar from "./components/TabBar";
import StoreUpdateDialog from "./components/StoreUpdateDialog";
import UpdateDialog from "./components/UpdateDialog";
import { begin, finish, working, type StorePhase } from "./storeUpdate";
import PaneHeader from "./components/PaneHeader";
import CopyStatus from "./components/CopyStatus";
import SmbCopy, { type SmbHost } from "./components/SmbCopy";
import { SMB_COPY } from "./smbCopyStore";
import { fetchCopied } from "./components/RdpTransfers";
import StatusBar, { type StatusBarTab } from "./components/StatusBar";
import HostSearch, { MAX_ROWS } from "./components/HostSearch";
import TeamDialog, { ageText } from "./components/TeamDialog";
import { TeamDeleteDialog } from "./components/TeamChange";
import TeamPanel from "./components/TeamPanel";
import CommandPanel, { forgetCommandValues, type CommandNear, type CommandTarget } from "./components/CommandPanel";
import type { NetTool } from "./components/NetTools";
import ToolsPanel, { type BroadcastState } from "./components/ToolsPanel";
import { ChromeIcon, IconButton } from "./chromeIcons";
import { installEscape, useEscape } from "./escape";
import { ESC } from "./escapeStack";
import { canRun } from "./bulkRun";
import AutoLockOffer, { autoLockAsked } from "./components/AutoLockOffer";
import { bulkRunning, dropHeld } from "./bulkRunStore";
import { checkDaily, configRunning, forgetConfigList, loadConfigList } from "./configListStore";
import { readRunning } from "./deviceReadStore";
import { forgetNet, netRunning } from "./netRunStore";
import { isIp } from "./netTables";
import { captureRunning, dropCapture } from "./captureStore";
import { configKind, deviceKinds, kindsVersion, mayHaveDocker, mayBeLinux, mayBeWindows, nameKind, netKind, onKinds, pageKind, rememberKinds, serverKind, type FoundKind } from "./deviceKind";
import { FIREWALL_KINDS } from "./firewall";
import { canCheck, checkEnded, checkFailed, checkStarted, checkTarget, dueHosts, folderHealth, forgetOld, hostSum, type CheckRecords, type HostState } from "./hostCheck";
import { isPicked, pickAll, pickNone, togglePick, withoutClosed, type Picked } from "./broadcast";
import { hostCounts, searchNodes } from "./search";
import { hostsAt, macForms, readAddress, type Address } from "./address";
import { firstStop } from "./jump";
import { calcNetwork, calcRows } from "./ipCalc";
import { forgetPassword } from "./passwordStore";
import { openMatters, type WatchState } from "./deviceWatch";
import type { PasteState } from "./safePaste";
import { guessPage, guessWebPage, isKnownPage, PAGES, pageText } from "./management";
import DeviceKindDialog from "./components/DeviceKindDialog";
import ManagementDialog from "./components/ManagementDialog";
import VirtualImport from "./components/VirtualImport";
import IpScan, { type ScanStart } from "./components/IpScan";
import { subnetOf } from "./ipScan";
import DeletedHosts from "./components/DeletedHosts";
import DockerWindow, { type DockerStart } from "./components/DockerWindow";
import { dockerHosts, titleInGroup } from "./docker";
import LinuxServices, { type LinuxServicesStart } from "./components/LinuxServices";
import WindowsServer, { type WindowsServerStart } from "./components/WindowsServer";
import DuplicateHosts from "./components/DuplicateHosts";
import BetaStart from "./components/BetaStart";
import EncryptHosts, { isOldVault, wasAsked } from "./components/EncryptHosts";
import { sourceOfPage, startAddress } from "./virtualImport";
import ExternalTools from "./components/ExternalTools";
import ConfigTemplates, { forgetTemplateTable } from "./components/ConfigTemplates";
import FileServer from "./components/FileServer";
import Tunnels from "./components/Tunnels";
import LiveMonitor from "./components/LiveMonitor";
import RouteTrace from "./components/RouteTrace";
import type { MonitorTarget } from "./monitor";
import { monitorNow, monitorRecord, onMonitorNews, startMonitor } from "./monitorStore";
import { NEW_VAULT_AUTO_LOCK, setLocked } from "./lockState";
import { closeFileServer, fileServerOpen, fileServerSending } from "./tftpStore";
import { forgetTunnels, loadTunnels, tunnelsInUse, tunnelsMoved, useTunnels } from "./tunnelStore";
import { hasTag, knownTags } from "./tags";
import { useSmartFolders, type SmartView } from "./useSmartFolders";
import { folderChoices, hostsOf, pick, single, type Selection } from "./selection";
import { openAction } from "./sessions";
import { DEFAULT_LINE, lineText, onNetwork, protocolTag } from "./serial";
import { hasTransfers, mayStop } from "./stopTransfers";
import { sftpQueue } from "./sftpQueue";
import { transfers } from "./transfers";
import { bareHandover, type Handover } from "./handover";
import { answered, BACK_EVENT, listenHere, onReport, order, sendToWindow, windowTitle, type FromTab, type TerminalCallbacks, type WindowTab } from "./tabWindows";
import { useNativeRdp, useSmbShares } from "./platform";
import { useTabDrag } from "./tabDrag";
import { barBox, changeSplit, joinTabs, paneBox, partnerOf, ratioAt, splitOf, swapped, turned, withoutTabs, type Split, type SplitDirection } from "./split";
import { moveInGroup, stableOrder } from "./tabOrder";
import { filterLayout, layoutOf, openTabFor } from "./workspaces";
import { dropBefore, hostCount, rightIn, teamOffered, teamSummary, withExpanded, withTeam, type TeamState } from "./team";
import { EMPTY_HISTORY, syncHistory } from "./tabHistory";
import { COLOR_NAMES, lineTone, markText, markTint, STATUS_DOT, tone } from "./colors";
import { NodeIcon } from "./icons";
import { detectLang, getLang, setLang, suggestLang, t, useLang } from "./i18n";

interface Tab {
  key: string;
  target: Target;
  title: string;
  status: TabStatus;
  protocol: Protocol;
  sessionId: string | null;
  sftpOpen: boolean;
  /** Null until the SFTP probe (or the host's setting) has answered. */
  sftpSupported: boolean | null;
  /** Outdated SSH algorithms in use because the server offers nothing newer. */
  weakCrypto: string[];
  /** Null until the connection is up. */
  keyExchange: KeyExchange | null;
  /** How the SSH server names itself; empty until its first output. */
  serverId: string;
  /** Session logging chosen on this tab, kept over reconnects; null = the setting decides. */
  log: boolean | null;
  /** File the session is being logged to; null while logging is off. */
  logPath: string | null;
  /** Bumped by "Reconnect": the view is mounted again and opens a new session. */
  attempt: number;
  /** When the current connection came up (ms since the epoch). */
  connectedAt: number | null;
  /** Remote desktop size of an embedded RDP / VNC session. */
  resolution: { w: number; h: number } | null;
  /** Paste that goes out line by line. */
  paste: PasteState | null;
  /** Changes on the device that are not final yet; kept when the connection drops. */
  watch: WatchState;
  /** The host's settings changed after the tab opened. */
  stale: boolean;
  /** RDP mode chosen from the host's menu for this tab; the saved mode otherwise. */
  rdpMode?: RdpMode;
  /** The terminal is in a window of its own. */
  windowed: boolean;
}

/** A host whose shares are opened in File Explorer. */
interface ShareHost {
  target: Target;
  title: string;
  /** Address without scheme, path and port. */
  host: string;
}

/** A remote file open in the editor. */
interface EditedFile {
  sessionId: string;
  tabKey: string;
  title: string;
  path: string;
  file: RemoteText;
  /** Unsaved edits, kept while the vault is locked. */
  draft: Draft | null;
}

/** Menus of the top bar and (`split`, `workspaces`) the status bar; `anchor` is the button they hang from. */
type Popover = { kind: "main" | "new" | "tabs" | "theme" | "split" | "workspaces" | "network"; anchor: HTMLElement; x: number; y: number };

type Overlay = "quick" | "palette" | "import" | "settings" | null;

const TERMINAL_PROTOCOLS: Protocol[] = ["ssh", "sftp", "serial"];
const SSH_PROTOCOLS: Protocol[] = ["ssh", "sftp"];
/** SSH servers and web pages rarely offer Windows shares; there the entry was only in the way. */
const sharesFiles = (protocol: Protocol) => protocol !== "web" && !TERMINAL_PROTOCOLS.includes(protocol);
/** Tags offered in a host's menu, the most frequent ones. */
const MENU_TAGS = 20;
const NOTHING_OPEN: WatchState = { rollback: null, unsaved: null };
/** A paste that waits longer than this for its device no longer holds the automatic lock back. */
const PASTE_WAIT_MS = 5 * 60_000;
const NO_COMMANDS: CommandLibrary = { commands: [], groups: [] };
const DEFAULT_PORT: Partial<Record<Protocol, number>> = { ssh: 22, sftp: 22, rdp: 3389, vnc: 5900 };
const DISPLAY_PROTOCOLS: Protocol[] = ["rdp", "vnc"];

/** Without red, so a red group is always one the user has marked. */
const GROUP_COLORS = [
  { border: "border-sky-500", text: "text-sky-400", bg: "bg-sky-500/15" },
  { border: "border-emerald-500", text: "text-emerald-400", bg: "bg-emerald-500/15" },
  { border: "border-amber-500", text: "text-amber-400", bg: "bg-amber-500/15" },
  { border: "border-violet-500", text: "text-violet-400", bg: "bg-violet-500/15" },
  { border: "border-teal-500", text: "text-teal-400", bg: "bg-teal-500/15" },
];
const GENERAL_COLOR = { border: "border-slate-600", text: "text-slate-400", bg: "bg-slate-500/15" };

interface TabGroup {
  id: string;
  label: string;
  color: (typeof GROUP_COLORS)[number];
  /** Colour mark of the group's folder; replaces `color`. */
  mark: string | null;
  tabs: Tab[];
}

/** Which host a Docker window is for. */
const dockerKey = ({ target, address }: DockerStart) => (target.kind === "node" ? target.id : `${target.username ?? ""}@${address}:${target.port ?? ""}`);

/** Group of a host's tab: its (inherited) panel, else its folder, else none. */
function tabGroupOf(tab: Tab, nodes: Map<string, TreeNode>): { id: string; label: string; mark: string | null } {
  const node = tab.target.kind === "node" ? nodes.get(tab.target.id) : undefined;
  // The containers of a host stand together under its name.
  const { docker } = tab.target;
  if (docker?.host) return { id: `docker:${tab.target.kind === "node" ? tab.target.id : docker.host}`, label: node?.name ?? docker.host, mark: node?.color ?? null };
  if (node?.panel) return { id: `panel:${node.panel}`, label: node.panel, mark: null };
  const folder = node?.parent ? nodes.get(node.parent) : undefined;
  // By id, not name: two customers can both have a "Linux" folder.
  return folder ? { id: `folder:${folder.id}`, label: folder.name, mark: folder.color } : { id: "", label: "", mark: null };
}

/** Stable colour for a group, so it does not change as other groups come and go. */
function groupColor(id: string) {
  let hash = 0;
  for (const ch of id) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return GROUP_COLORS[hash % GROUP_COLORS.length];
}

/**
 * Group open tabs by panel or folder, in the order the groups were opened.
 * Root-level hosts and ad-hoc tabs come first, ungrouped (`id` "").
 */
function groupTabs(tabs: Tab[], nodes: Map<string, TreeNode>): TabGroup[] {
  const groups = new Map<string, TabGroup>();
  for (const tab of tabs) {
    const { id, label, mark } = tabGroupOf(tab, nodes);
    let g = groups.get(id);
    if (!g) {
      g = { id, label, color: id ? groupColor(id) : GENERAL_COLOR, mark, tabs: [] };
      groups.set(id, g);
    }
    g.tabs.push(tab);
  }
  return [...groups.values()].sort((a, b) => Number(!!a.id) - Number(!!b.id));
}

/** Pause between the connections of "Open all", so they do not all start at once. */
const OPEN_ALL_DELAY_MS = 300;
/** How often the team lists are looked for again. */
const TEAM_REFRESH_MS = 10 * 60_000;
/** Notice in the status bar: the new version, or how far its download from the Store is. */
function updateNotice(update: UpdateInfo | null, phase: StorePhase): { label: string; title: string } | null {
  if (!update) return null;
  if (phase.step === "downloading") return { label: `${Math.round(phase.share * 100)}%`, title: t("update.store_downloading") };
  if (phase.step === "ready") return { label: t("update.store_badge_ready"), title: t(update.store ? "update.store_ready" : "update.app_ready") };
  if (update.dismissed) return null;
  if (!update.latestVersion) return { label: t("update.store_badge_new"), title: t("update.available_unknown") };
  return { label: `v${update.latestVersion}`, title: t("update.badge", { version: update.latestVersion }) };
}

/** Pause between the start and the automatic update check. */
const UPDATE_CHECK_DELAY_MS = 4000;

/** Address and TCP port to test for a connection; web connections store a URL. */
function servicePort(host: string, port: number | null, protocol: Protocol): { host: string; port: number | null } {
  if (protocol !== "web") return { host, port: port ?? DEFAULT_PORT[protocol] ?? null };
  try {
    const url = new URL(host.includes("://") ? host : `https://${host}${port ? `:${port}` : ""}`);
    return { host: url.hostname.replace(/^\[|\]$/g, ""), port: Number(url.port) || (url.protocol === "http:" ? 80 : 443) };
  } catch {
    return { host, port };
  }
}

const isTerminal = (tab: Tab) => tab.protocol === "ssh" || tab.protocol === "serial";

/** Only terminals can share the tab area. */
const canSplit = (tab: Tab) => isTerminal(tab) && !tab.windowed;

/** Lines are on their way to the device or wait for a decision; nothing else may be typed in between. */
const isPasting = ({ paste }: Tab) => !!paste && paste.phase !== "done" && paste.hold?.kind !== "closed";

/** Only SSH terminals can move to another window, once there is one to move. */
const canLeave = (tab: Tab) => tab.protocol === "ssh" && !tab.windowed && !!tab.sessionId && (tab.status === "connected" || tab.status === "closed");

/** A window that does not give its terminal back by then is closed without asking. */
const BACK_LIMIT_MS = 6000;

/** Give the keyboard to a terminal in view, or to the login it is asking for. */
function focusPane(key: string) {
  const pane = document.querySelector(`[data-pane="${key}"]`);
  const field = pane?.querySelector<HTMLElement>("[data-ask] input, [data-ask] button") ?? pane?.querySelector<HTMLElement>(".xterm-helper-textarea");
  field?.focus();
}

/** The tab can show the SFTP panel: the server offers SFTP on a session of this tab. */
function hasSftp(tab: Tab): boolean {
  return SSH_PROTOCOLS.includes(tab.protocol) && !!tab.sessionId && tab.sftpSupported === true;
}

/** Speed and format of a tab on a serial port. */
function serialLineOf(tab: Tab, node: TreeNode | undefined): string | null {
  if (tab.protocol !== "serial") return null;
  return lineText((tab.target.kind === "adhoc" ? tab.target.serial_line : node?.serialLine) ?? DEFAULT_LINE);
}

/** The SFTP panel is on screen; `sftpOpen` alone may still wait for the server's answer. */
function sftpShown(tab: Tab): boolean {
  return tab.sftpOpen && hasSftp(tab);
}

/** Focus is in a text field or a terminal, where Ctrl+D belongs to the input. */
/** Commands of the palette that basic mode shows only when they are searched for. */
const ADVANCED_ACTIONS = new Set(["new-smart", "calc", "run", "config", "config-search", "config-audit", "config-daily", "check", "inventory", "where", "firewall-query", "packet-capture", "tools", "net-trace", "net-template", "net-tftp", "net-tunnel", "docker", "linsrv", "winsrv"]);
/** How often the app looks which hosts are due for a check. */
const CHECK_TICK_MS = 2000;

function isTyping(): boolean {
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body) return false;
  return el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName) || !!el.closest(".xterm, canvas");
}

export default function App() {
  useLang();
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [askEncrypt, setAskEncrypt] = useState(() => !wasAsked());
  /** The vault has not been open since the app was started. */
  const justStarted = useRef(true);
  if (status?.unlocked) justStarted.current = false;
  /** The personal tree, the only one that can be changed here. */
  const [ownTree, setTree] = useState<Tree>({ roots: [], nodes: [] });
  const [team, setTeam] = useState<TeamState | null>(null);
  /** The lists could not be loaded, so nobody knows whether there are any. */
  const [teamUnread, setTeamUnread] = useState(false);
  const [teamBusy, setTeamBusy] = useState(false);
  /** The window about team lists; `start` = folder for a new list. */
  const [teamOpen, setTeamOpen] = useState<{ start: string | null; manage?: string } | null>(null);
  /** Editor for a node of a team list. */
  const [teamEditor, setTeamEditor] = useState<{ list: string; target: EditorTarget; propose: boolean } | null>(null);
  /** Nodes of a team list to be deleted after a question. */
  const [teamDelete, setTeamDelete] = useState<{ list: string; ids: string[]; propose: boolean } | null>(null);
  const teamEditable = useMemo(() => new Set(team?.lists.filter((list) => list.isAdmin).map((list) => list.id)), [team]);
  /** The personal tree and the lists of the team. */
  const tree = useMemo(() => withTeam(ownTree, team?.tree ?? null), [ownTree, team]);
  const [selection, setSelection] = useState<Selection>(() => single(null));
  const selected = selection.id;
  /** Select one row; this ends a selection of several. */
  const setSelected = useCallback((id: string | null) => setSelection(single(id)), []);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeTab, setActiveTab] = useState<string | null>(null);
  /** Pairs of SSH tabs shown together; the active tab is the one with the keyboard. */
  const [splits, setSplits] = useState<Split[]>([]);
  const splitsRef = useRef(splits);
  splitsRef.current = splits;
  const [editor, setEditor] = useState<EditorTarget | null>(null);
  const [overlay, setOverlay] = useState<Overlay>(null);
  /** Folder the import / export dialog opens for. */
  const [exportFolder, setExportFolder] = useState<string | null>(null);
  const [exportFirst, setExportFirst] = useState(false);
  const [library, setLibrary] = useState<CommandLibrary>(NO_COMMANDS);
  /** Connected terminals by tab. */
  const terminals = useRef(new Map<string, TerminalHandle>());
  /** Tabs on their way to a window. */
  const leaving = useRef(new Set<string>());
  /** Terminals that came back from a window, until their view has opened. */
  const handovers = useRef(new Map<string, Handover>());
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** The last change to several hosts, while it can be taken back. */
  const [bulkDone, setBulkDone] = useState<string | null>(null);
  const [bulkOpen, setBulkOpen] = useState(false);
  /** Window for a command on several hosts. */
  const [bulkCommand, setBulkCommand] = useState<BulkCommandStart | null>(null);
  const [newKeys, answerNewKeys] = useNewKeys();
  const [jumpQuestion, answerJump] = useJumpQuestions();
  const [configBackup, setConfigBackup] = useState<ConfigBackupStart | null>(null);
  const [deviceRead, setDeviceRead] = useState<{ show: "check" | "inventory"; ids: string[]; results?: boolean } | null>(null);
  const [netWhere, setNetWhere] = useState<NetWhereStart | null>(null);
  /** Device whose ports are shown in a window. */
  const [portsOf, setPortsOf] = useState<string | null>(null);
  const [firewallQuery, setFirewallQuery] = useState<FirewallQueryStart | null>(null);
  const [packetCapture, setPacketCapture] = useState<{ id: string | null } | null>(null);
  /** Window with the session logs; `host: null` = of every host. */
  const [sessionLogs, setSessionLogs] = useState<{ owner: LogOwner | null } | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ node: TreeNode; x: number; y: number } | null>(null);
  const [tabMenu, setTabMenu] = useState<{ key: string; x: number; y: number } | null>(null);
  const [smartMenu, setSmartMenu] = useState<{ view: SmartView; x: number; y: number } | null>(null);
  /** Tabs saved under a name. */
  const [workspaces, setWorkspaces] = useState<Workspace[]>([]);
  /** Workspace being changed; `workspace: null` = a new one. */
  const [workspaceEdit, setWorkspaceEdit] = useState<{ workspace: Workspace | null } | null>(null);
  /** Counts up to stop a layout that is still opening its tabs. */
  const layoutRun = useRef(0);
  const closeSmartMenu = useCallback(() => setSmartMenu(null), []);
  /** Smart folder being changed; `folder: null` = a new one. */
  const [smartEdit, setSmartEdit] = useState<{ folder: SmartFolder | null } | null>(null);
  /** Host or folder whose device type is being chosen. */
  const [kindFor, setKindFor] = useState<string | null>(null);
  /** SSH host whose management page gets an address of its own. */
  const [pageOf, setPageOf] = useState<TreeNode | null>(null);
  /** The import from Proxmox, VMware or Nutanix is open, with this address to start with. */
  const [ipScan, setIpScan] = useState<ScanStart | null>(null);
  const [duplicates, setDuplicates] = useState(false);
  const [deletedOpen, setDeletedOpen] = useState(false);
  /** The host or folder deleted last, to undo it. */
  const [justDeleted, setJustDeleted] = useState<{ entry: string; name: string } | null>(null);
  /** A restored node, shown as soon as the tree has it. */
  const [toReveal, setToReveal] = useState<string | null>(null);
  /** SSH host whose Docker containers are shown. */
  const [docker, setDocker] = useState<DockerStart | null>(null);
  /** Windows server whose services and events are shown. */
  const [linuxServices, setLinuxServices] = useState<LinuxServicesStart | null>(null);
  const [windowsServer, setWindowsServer] = useState<WindowsServerStart | null>(null);
  /** Read again when the window closes: it may have found Docker on a new host. */
  const withDocker = useMemo(() => dockerHosts(), [docker]);
  const [importAt, setImportAt] = useState<{ source: VirtualSource; address: string } | null>(null);
  const [tools, setTools] = useState<ExternalTool[]>([]);
  /** Window with the list of external tools. */
  const [toolsOpen, setToolsOpen] = useState(false);
  /** Window of a network tool; `device` = address to start the file server with. */
  const tunnels = useTunnels();
  const [netTool, setNetTool] = useState<{ kind: NetTool["id"]; device?: string; target?: MonitorTarget; host?: string } | null>(null);
  /** Host or folder whose tags are being changed. */
  const [tagsOf, setTagsOf] = useState<TreeNode | null>(null);
  /** Address selected in a terminal. */
  const [selectedAddress, setSelectedAddress] = useState<{ key: string; address: Address } | null>(null);
  /** IP calculator, with this text to start with. */
  const [calc, setCalc] = useState<string | null>(null);
  const [generator, setGenerator] = useState(false);
  /** Tab whose countdown is being looked at. */
  const [rollbackOf, setRollbackOf] = useState<string | null>(null);
  const [portTest, setPortTest] = useState<{ title: string; host: string; port: number | null; near: string | null } | null>(null);
  /** Opened in the Windows RDP client: whether they are still connected is not known. */
  const [openedOutside, setOpenedOutside] = useState<Pick<Tab, "target" | "title">[]>([]);
  /** Window asking for a share name. */
  const [shareName, setShareName] = useState<ShareHost | null>(null);
  /** Window asking for the login of a share. */
  const [shareLogin, setShareLogin] = useState<(ShareHost & { share: string; username: string; domain: string }) | null>(null);
  const [edited, setEdited] = useState<EditedFile | null>(null);
  /** Asks the open editor for edits that are not saved. */
  const editedDraft = useRef<(() => Draft | null) | null>(null);
  const [savedFile, setSavedFile] = useState<{ tabKey: string; path: string } | null>(null);
  const saveEdited = useCallback(
    async (file: EditedFile, content: string, lineEnding: LineEnding, expected: string | null, sudo: Sudo | null) => {
      const result = await (sudo
        ? api.sftpSudoWriteText(file.sessionId, file.path, content, lineEnding, expected, sudo.password)
        : api.sftpWriteText(file.sessionId, file.path, content, lineEnding, expected));
      setSavedFile({ tabKey: file.tabKey, path: file.path });
      return result;
    },
    [],
  );
  const closeTabMenu = useCallback(() => setTabMenu(null), []);
  // Shown password (cleared when the dialog closes or the vault locks).
  const [reveal, setReveal] = useState<({ nodeId: string; nodeName: string } & RevealedPassword) | null>(null);
  const closeReveal = useCallback(() => setReveal(null), []);
  const [hostStatus, setHostStatus] = useState<Record<string, HostState>>({});
  const [recent, setRecent] = useState<RecentEntry[]>([]);
  const [treeFlash, setTreeFlash] = useState<{ id: string; n: number } | null>(null);
  const checks = useRef<CheckRecords>(new Map());
  const closeMenu = useCallback(() => setMenu(null), []);
  /** Section the settings open with. */
  const [settingsStart, setSettingsStart] = useState<Section>();
  useEffect(() => {
    if (overlay !== "settings") setSettingsStart(undefined);
  }, [overlay]);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const teamRef = useRef(team);
  teamRef.current = team;
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  /** Tabs are only remembered after the restore step of this unlock has run. */
  const restoredRef = useRef(false);
  /** The vault was opened although its file was changed: connect to nothing by itself. */
  const changedRef = useRef(false);
  const lastActivity = useRef(Date.now());
  /** Locked with the sessions going on: this page stays, hidden behind the lock screen. */
  const [kept, setKept] = useState(false);
  const keptRef = useRef(false);
  const locked = kept && !status?.unlocked;
  useLayoutEffect(() => setLocked(locked), [locked]);
  /** Asked once whether a vault that never locks itself should. */
  const [askAutoLock, setAskAutoLock] = useState(() => !autoLockAsked());
  const [settingsLoaded, setSettingsLoaded] = useState(false);
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const updateRef = useRef(update);
  /** Update inside the app; goes on while its dialog is closed. */
  const [storePhase, setStorePhase] = useState<StorePhase>({ step: "offered" });
  const storePhaseRef = useRef(storePhase);
  const moveStorePhase = useCallback((next: StorePhase) => {
    storePhaseRef.current = next;
    setStorePhase(next);
  }, []);
  const takeUpdate = useCallback(
    (found: UpdateInfo) => {
      // What was downloaded or went wrong belongs to the version found before.
      if (!working(storePhaseRef.current) && updateRef.current?.latestVersion !== found.latestVersion) moveStorePhase({ step: "offered" });
      updateRef.current = found;
      setUpdate(found);
    },
    [moveStorePhase],
  );
  const nativeRdp = useNativeRdp();
  const smbAvailable = useSmbShares();
  const smbShares = smbAvailable && settings.smb.enabled;
  const [updateOpen, setUpdateOpen] = useState(false);
  /** The quick search shows its result list. */
  const [searchOpen, setSearchOpen] = useState(false);
  /** A panel edge is being dragged. */
  const [dragging, setDragging] = useState(false);
  const showUpdate = useCallback((found: UpdateInfo) => {
    takeUpdate(found);
    setUpdateOpen(true);
  }, [takeUpdate]);
  const wantsBetas = settings.general.beta_updates;
  // Quiet update check once per start, after the window has settled, and again
  // when betas are switched on or off.
  useEffect(() => {
    if (!settingsLoaded) return;
    if (!wantsBetas && updateRef.current?.beta && !working(storePhaseRef.current)) {
      updateRef.current = null;
      setUpdate(null);
      setUpdateOpen(false);
      moveStorePhase({ step: "offered" });
    }
    const timer = window.setTimeout(() => {
      if (!settingsRef.current.general.check_updates_on_startup) return;
      api
        .checkForUpdates(false)
        .then((result) => {
          if (result.status === "update_available") takeUpdate(result.update);
        })
        .catch(() => undefined);
    }, UPDATE_CHECK_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [settingsLoaded, wantsBetas, takeUpdate, moveStorePhase]);
  // UI language: the saved choice, else a suggestion from the OS language.
  const language = settings.general.language ?? null;
  useEffect(() => {
    void setLang(language ?? detectLang());
  }, [language]);
  /** The first start of a beta has something to tell. */
  const [betaNotice, setBetaNotice] = useState<BetaNotice | null>(null);
  useEffect(() => {
    if (!settingsLoaded) return;
    void api.betaNotice().then(setBetaNotice).catch(() => undefined);
  }, [settingsLoaded]);
  function closeBetaNotice() {
    setBetaNotice(null);
    void api.betaNoticeSeen().catch(() => undefined);
  }
  const saveLanguage = useCallback(async (lang: string) => {
    void setLang(lang);
    const prev = settingsRef.current;
    try {
      setSettings(await api.updateSettings({ ...prev, general: { ...prev.general, language: lang } }));
    } catch (err) {
      setError(errorText(err));
    }
  }, []);

  // Theme: "system" follows the OS colour scheme live.
  const [systemLight, setSystemLight] = useState(() => window.matchMedia("(prefers-color-scheme: light)").matches);
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const on = (e: MediaQueryListEvent) => setSystemLight(e.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  /** Ready-made command packs switched on or off in the command vault; stored at once. */
  const changePacks = useCallback(async (packs: AppSettings["commands"]["packs"]) => {
    const prev = settingsRef.current;
    const draft = { ...prev, commands: { ...prev.commands, packs } };
    setSettings(draft);
    try {
      await api.updateSettings(draft);
    } catch (err) {
      setSettings(prev);
      setError(errorText(err));
    }
  }, []);
  /** Bookmarks and speed limit chosen in the SFTP panel. */
  const saveSftp = useCallback(async (patch: Partial<AppSettings["sftp"]>) => {
    const prev = settingsRef.current;
    const draft = { ...prev, sftp: { ...prev.sftp, ...patch } };
    setSettings(draft);
    try {
      setSettings(await api.updateSettings(draft));
    } catch (err) {
      setSettings(prev);
      setError(errorText(err));
    }
  }, []);
  const saveGeneral = useCallback(
    async (patch: Partial<AppSettings["general"]>) => {
      const prev = settingsRef.current;
      const draft = { ...prev, general: { ...prev.general, ...patch } };
      setSettings(draft);
      try {
        setSettings(await api.updateSettings(draft));
      } catch (err) {
        setSettings(prev);
        setError(errorText(err));
      }
    },
    [],
  );
  /** Picked in the open settings, not saved yet. */
  const [preview, setPreview] = useState<Pick<AppSettings["general"], "look" | "theme"> | null>(null);
  const theme = preview?.theme ?? settings.general.theme;
  const themeDef = resolveTheme(theme, systemLight);
  const terminalTheme = resolveTerminalTheme(settings.terminal.theme, themeDef);
  useEffect(() => applyTheme(themeDef), [themeDef]);
  const look = resolveLook(preview?.look ?? settings.general.look, status?.initialized ?? true);
  const { fresh, cabin } = look;
  useLayoutEffect(() => applyLook(look), [look]);
  // The first start of a version with looks: nothing changes for who used the app before, but they are told once.
  const [looksNew, setLooksNew] = useState(false);
  const lookOpen = settingsLoaded && settings.general.look === null;
  const modeOpen = settingsLoaded && settings.general.advanced === null;
  const advanced = resolveAdvanced(settings.general.advanced, status?.initialized ?? true);
  useLayoutEffect(() => applyAdvanced(advanced), [advanced]);
  const usedBefore = !!status?.unlocked;
  useEffect(() => {
    if (!(lookOpen || modeOpen) || !usedBefore) return;
    if (lookOpen) setLooksNew(true);
    void saveGeneral({ ...(lookOpen && { look: CLASSIC.id }), ...(modeOpen && { advanced: resolveAdvanced(null, true) }) });
  }, [lookOpen, modeOpen, usedBefore, saveGeneral]);
  // Native title bar. "system" clears the override: a forced window theme would
  // also pin prefers-color-scheme and hide later OS changes from the listener above.
  const windowTheme = theme === SYSTEM_THEME ? null : themeDef.mode;
  useEffect(() => {
    getCurrentWindow().setTheme(windowTheme).catch(() => undefined);
  }, [windowTheme]);

  const termPrefs = useMemo(
    () => ({
      fontFamily: settings.terminal.font_family,
      fontSize: settings.terminal.font_size,
      scrollback: settings.terminal.scrollback,
      rightClickPaste: settings.terminal.right_click_paste,
      copyOnSelect: settings.terminal.copy_on_select,
      highlight: settings.terminal.highlight,
      pasteConfirm: settings.terminal.paste_confirm,
      theme: terminalTheme.terminal,
      minContrast: terminalTheme.minContrast ?? 1,
    }),
    [settings.terminal, terminalTheme],
  );
  /** Open SSH tabs for copying between servers. */
  const sftpServers = useMemo(
    () =>
      tabs
        .filter((tb) => SSH_PROTOCOLS.includes(tb.protocol) && tb.sftpSupported !== false)
        .map((tb) => ({ tabKey: tb.key, title: tb.title, sessionId: hasSftp(tb) && tb.status === "connected" ? tb.sessionId : null })),
    [tabs],
  );
  const sftpPrefs = useMemo(
    () => ({
      defaultLocalDir: settings.sftp.default_local_dir,
      showHidden: settings.sftp.show_hidden,
      overwrite: settings.sftp.overwrite,
      speedLimit: settings.sftp.speed_limit_kb,
      bookmarks: settings.sftp.bookmarks ?? [],
    }),
    [settings.sftp],
  );
  useEffect(() => void api.sftpSpeedLimit(settings.sftp.speed_limit_kb).catch(() => undefined), [settings.sftp.speed_limit_kb]);
  // Transfers wait while their tab has no connection.
  useEffect(() => {
    sftpQueue.connected(new Map(tabs.filter((tb) => SSH_PROTOCOLS.includes(tb.protocol)).map((tb) => [tb.key, tb.status === "connected" ? tb.sessionId : null])));
  }, [tabs]);
  const reconnectAttempts = settings.display.auto_reconnect ? settings.display.reconnect_attempts : 0;

  // Hide the WebView's own menu (Reload/Inspect) outside text fields; the tree has its own.
  useEffect(() => {
    const onMenu = (e: MouseEvent) => {
      const el = e.target as HTMLElement | null;
      if (el?.closest("input, textarea, [contenteditable='true'], .xterm")) return;
      e.preventDefault();
    };
    window.addEventListener("contextmenu", onMenu);
    return () => window.removeEventListener("contextmenu", onMenu);
  }, []);

  useEffect(() => {
    api
      .appInfo()
      .then((info) => {
        setVersion(info.version);
        suggestLang(info.setupLanguage);
      })
      .catch(() => undefined)
      .then(() => api.vaultStatus())
      .then((st) => {
        setStatus(st);
        void api.selfUpdateCleanup().catch(() => undefined);
        return api.getSettings().then(async (loaded) => {
          // Read before the start-up sign goes, or English would flash by.
          await setLang(loaded.general.language ?? detectLang());
          // Same render as the settings, or the default language would be saved over the chosen one.
          setSettingsLoaded(true);
          setSettings(loaded);
          // Stored before the vault is created, which would then count as one from before.
          const { look, advanced } = loaded.general;
          if (!st.initialized && (look === null || advanced === null)) {
            const first = { ...loaded, general: { ...loaded.general, look: look ?? resolveLook(null, false).id, advanced: resolveAdvanced(advanced, false) } };
            setSettings(first);
            await api.updateSettings(first);
          }
        });
      })
      .catch((err) => setError(errorText(err)))
      .finally(endSplash);
  }, []);

  useEffect(() => {
    if (!settingsLoaded) return;
    setSplashShown(settings.general.startup_animation);
    setSplashSound(settings.general.startup_sound);
  }, [settingsLoaded, settings.general.startup_animation, settings.general.startup_sound]);

  /** What closing these tabs would leave open on their devices; null = nothing. */
  function openTexts(closing: Tab[]): string | null {
    const lines = closing.flatMap((tb) => [
      ...(tb.paste && tb.paste.phase !== "done" ? [t("paste.close", { name: tb.title, done: tb.paste.done, n: tb.paste.lines.length })] : []),
      ...openMatters(tb.watch, settingsRef.current.terminal.unsaved_warning, Date.now()).map((m) => t(m.key, { device: m.device, minutes: m.minutes, command: m.command })),
    ]);
    return lines.length > 0 ? lines.join("\n\n") : null;
  }

  /**
   * Ask about everything that ends with the app; false = keep it open.
   * `tabsToo`: also when nothing but tabs would be lost.
   */
  async function mayLeave(tabsToo: boolean): Promise<boolean> {
    const keys = tabsRef.current.map((tb) => tb.key);
    const quit = (text: string) => ask(text, { title: "RustRemote", kind: "warning", okLabel: t("app.quit"), cancelLabel: t("common.cancel") });
    if (editedDraft.current?.() && !(await quit(t("fileedit.quit_confirm")))) return false;
    if ((bulkRunning() || configRunning() || readRunning() || captureRunning()) && !(await quit(t("run.quit_confirm")))) return false;
    const server = fileServerOpen() ? t("nettools.quit_confirm") : monitorRecord() ? t("monitor.quit_confirm") : null;
    const inUse = tunnelsInUse();
    const open = [openTexts(tabsRef.current), server, inUse > 0 && t("tunnel.quit_confirm", { n: inUse })].filter(Boolean).join("\n\n");
    if (open && !(await quit(open))) return false;
    // Asked even without "confirm on close": files would be cut off.
    const copying = [...keys, SMB_COPY];
    if (hasTransfers(copying, "quit")) return mayStop(copying, "quit");
    if (open || !tabsToo || keys.length === 0) return true;
    return quit(t("app.quit_confirm", { n: keys.length }));
  }

  // Ask before closing the window while sessions are open.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void getCurrentWindow()
      .onCloseRequested(async (event) => {
        // The app closes to be replaced; the user has already agreed.
        if (storePhaseRef.current.step === "installing") return;
        if (!(await mayLeave(settingsRef.current.general.confirm_on_close))) event.preventDefault();
      })
      .then((fn) => (unlisten = fn));
    return () => unlisten?.();
  }, []);

  /** Next step of an update inside the app: the download, then the installation. */
  async function continueUpdate({ store, latestVersion }: UpdateInfo) {
    const phase = storePhaseRef.current;
    if (begin(phase) === phase) return;
    // The dialog has told the number of open tabs.
    if (phase.step === "ready" && !(await mayLeave(false))) return;
    if (storePhaseRef.current !== phase) return;
    moveStorePhase(begin(phase));
    const onShare = (share: number) => {
      if (storePhaseRef.current.step === "downloading") moveStorePhase({ step: "downloading", share });
    };
    let outcome: StoreOutcome | SelfOutcome = "failed";
    try {
      if (phase.step === "ready") outcome = await (store ? api.storeUpdateInstall() : api.selfUpdateInstall());
      else outcome = await (store ? api.storeUpdateDownload(onShare) : api.selfUpdateDownload(latestVersion ?? "", onShare));
    } catch {
      // The log has the details, the dialog offers the page of the Store or the release.
    }
    moveStorePhase(finish(storePhaseRef.current, outcome));
  }

  useEffect(() => {
    if (!status?.unlocked) {
      setLibrary(NO_COMMANDS);
      setWorkspaces([]);
      setTools([]);
      setCommandPick(null);
      forgetCommandValues();
      forgetPassword();
      setGenerator(false);
      return;
    }
    let current = true;
    // The personal hosts do not depend on the lists of the team.
    const lists = api.teamState().catch((err) => {
      setTeamUnread(true);
      setError(errorText(err));
      return null;
    });
    Promise.all([api.treeLoad(), lists])
      .then(async ([own, teams]) => {
        setTree(own);
        setTeam(teams);
        const loaded = withTeam(own, teams?.tree ?? null);
        if (teams?.lists.length) void refreshTeam();
        api.recentList().then(setRecent).catch(() => undefined);
        const changed = changedRef.current;
        changedRef.current = false;
        const was = keptRef.current;
        keptRef.current = false;
        if (!changed && !was && settingsRef.current.general.restore_sessions && tabsRef.current.length === 0) {
          await openLayout(await api.lastSessionGet(), new Map(loaded.nodes.map((n) => [n.id, n])), 0);
        }
      })
      .catch((err) => setError(errorText(err)))
      .finally(() => {
        // Locked meanwhile: the empty tab bar must not replace the stored one after unlocking.
        if (current) restoredRef.current = true;
      });
    api.commandList().then(setLibrary).catch((err) => setError(errorText(err)));
    api.toolList().then(setTools).catch((err) => setError(errorText(err)));
    loadTunnels().catch((err) => setError(errorText(err)));
    api.workspaceList().then(setWorkspaces).catch((err) => setError(errorText(err)));
    return () => {
      current = false;
    };
    // openLayout only touches setters, refs and stable functions.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status?.unlocked]);

  /** Look for newer versions of the team lists. What fails is told in the status bar and the window. */
  const refreshTeam = useCallback(async () => {
    setTeamBusy(true);
    try {
      const next = await api.teamRefresh();
      // Not after the vault was locked meanwhile.
      if (restoredRef.current) setTeam(next);
    } catch (err) {
      if (restoredRef.current) setError(errorText(err));
    } finally {
      setTeamBusy(false);
    }
  }, []);
  const hasTeam = !!team?.lists.length;
  const offerTeam = teamOffered(settings.general.team_lists, team, teamUnread);
  useEffect(() => {
    if (!hasTeam) return;
    const timer = window.setInterval(() => void refreshTeam(), TEAM_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [hasTeam, refreshTeam]);

  // Remember open connection tabs and their splits for "restore last sessions"; a pane edge once it is let go.
  const layoutNow = useMemo(() => layoutOf(tabs, splits, activeTab), [tabs, splits, activeTab]);
  const layoutText = JSON.stringify(layoutNow);
  useEffect(() => {
    if (!status?.unlocked || !restoredRef.current || dragging) return;
    api.lastSessionSet(JSON.parse(layoutText) as Layout).catch(() => undefined);
  }, [layoutText, dragging, status?.unlocked]);

  /** What needs the vault until it is done: every lock ends it. */
  const stoppedByLock = () => bulkRunning() || configRunning() || captureRunning() || readRunning() || netRunning() || fileServerSending() || transfers.kinds([SMB_COPY]).length > 0;
  /** What a lock ends only when it closes the sessions. */
  const cutByLock = () => tunnelsMoved() || transfers.any() || tabsRef.current.some((tb) => tb.paste?.phase === "waiting" && Date.now() - tb.paste.sentAt < PASTE_WAIT_MS);
  // Auto-lock after the configured idle time.
  useEffect(() => {
    const mark = () => {
      lastActivity.current = Date.now();
    };
    const events = ["keydown", "mousedown", "mousemove", "wheel"] as const;
    for (const ev of events) window.addEventListener(ev, mark, { capture: true, passive: true });
    return () => {
      for (const ev of events) window.removeEventListener(ev, mark, { capture: true });
    };
  }, []);
  useEffect(() => {
    const minutes = settings.security.auto_lock_minutes;
    if (!status?.unlocked || minutes <= 0) return;
    lastActivity.current = Date.now();
    const timer = window.setInterval(() => {
      // Locking would stop a command half way through its hosts; the time starts when it is done.
      if (stoppedByLock() || (settingsRef.current.security.lock_closes_sessions && cutByLock())) lastActivity.current = Date.now();
      if (Date.now() - lastActivity.current >= minutes * 60_000) return lock();
      // Embedded Windows RDP and web pages lie above this page, which does not see the input there.
      api.appInUse().then((used) => {
        if (used) lastActivity.current = Date.now();
      }, () => undefined);
    }, 15_000);
    return () => window.clearInterval(timer);
    // lock only touches setters and the API.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status?.unlocked, settings.security.auto_lock_minutes]);

  // Windows has locked its screen. A command on several hosts is finished first; whoever is back by then goes on.
  useEffect(() => {
    if (!status?.unlocked || !settings.security.lock_with_windows) return;
    let timer: number | undefined;
    const watch = listenHere("windows-locked", () => {
      window.clearInterval(timer);
      const since = Date.now();
      const tryLock = () => {
        if (lastActivity.current > since) return window.clearInterval(timer);
        if (stoppedByLock() || (settingsRef.current.security.lock_closes_sessions && cutByLock())) return;
        window.clearInterval(timer);
        lock();
      };
      timer = window.setInterval(tryLock, 5000);
      tryLock();
    });
    return () => {
      watch.stop();
      window.clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status?.unlocked, settings.security.lock_with_windows]);
  // Behind the lock screen: the keyboard leaves the session, and gets it back afterwards.
  const wasLocked = useRef(false);
  useEffect(() => {
    if (locked) (document.activeElement as HTMLElement | null)?.closest("[data-app]") && (document.activeElement as HTMLElement).blur();
    else if (wasLocked.current && status?.unlocked) {
      void api.vaultUncover().catch(() => undefined);
      if (activeTab && !covered) focusPane(activeTab);
    }
    wasLocked.current = locked;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [locked]);

  // The daily backup of device configurations: not in the first minute, and never beside a run of the
  // person. It does not count as activity, a lock only leaves the rest for the next time.
  const treeRef = useRef(tree);
  treeRef.current = tree;
  useEffect(() => {
    if (!status?.unlocked) return;
    void loadConfigList().catch(() => undefined);
    const timer = window.setInterval(() => {
      if (!(bulkRunning() || readRunning() || netRunning() || captureRunning())) void checkDaily(treeRef.current);
    }, 60_000);
    return () => {
      window.clearInterval(timer);
      forgetConfigList();
    };
  }, [status?.unlocked]);

  const run = useCallback(async (action: () => Promise<Tree>) => {
    try {
      setTree(await action());
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  }, []);

  /** Open or close folders of either tree: at once on the screen, then stored. */
  const expandFolders = useCallback(async (ids: string[], expanded: boolean) => {
    const wanted = new Set(ids);
    setTree((prev) => withExpanded(prev, wanted, expanded));
    setTeam((prev) => prev && { ...prev, tree: withExpanded(prev.tree, wanted, expanded) });
    const ofTeam = new Set(teamRef.current?.tree.nodes.map((n) => n.id));
    const own = ids.filter((id) => !ofTeam.has(id));
    await Promise.all([...(own.length > 0 ? [api.setExpanded(own, expanded)] : []), ...ids.filter((id) => ofTeam.has(id)).map((id) => api.teamSetPrefs(id, { expanded }))]);
  }, []);

  const toggleFolder = useCallback((id: string, expanded: boolean) => {
    // Optimistic: flip locally, persist in the background.
    void expandFolders([id], expanded).catch((err) => setError(errorText(err)));
  }, [expandFolders]);

  const anyExpanded = tree.nodes.some((n) => n.isFolder && n.expanded);
  const toggleAllFolders = useCallback(() => {
    const expand = !tree.nodes.some((n) => n.isFolder && n.expanded);
    const changed = tree.nodes.filter((n) => n.isFolder && n.expanded !== expand).map((n) => n.id);
    if (changed.length > 0) expandFolders(changed, expand).catch((err) => setError(errorText(err)));
  }, [tree, expandFolders]);

  const duplicateNode = useCallback(async (id: string) => {
    try {
      const out = await api.duplicate(id);
      setTree(out.tree);
      setSelected(out.id);
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  }, []);

  async function removeNode(node: TreeNode) {
    const msg = node.isFolder ? t("app.delete_folder_confirm", { name: node.name }) : t("app.delete_confirm", { name: node.name });
    if (!(await confirmDelete(msg))) return;
    try {
      nodeDeleted(await api.remove(node.id), node);
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
    setSelected(null);
  }

  function nodeDeleted(after: { tree: Tree; deleted: string }, node: TreeNode) {
    setTree(after.tree);
    setJustDeleted({ entry: after.deleted, name: node.name });
  }

  function nodeRestored(back: Restored, name: string) {
    setTree(back.tree);
    setToReveal(back.id);
    const parent = back.tree.nodes.find((n) => n.id === back.id)?.parent;
    const folder = back.tree.nodes.find((n) => n.id === parent)?.name ?? t("app.root_option");
    setNotice(t(back.inPlace ? "deleted.restored" : "deleted.restored_elsewhere", { name, folder }));
  }

  async function undoDelete({ entry, name }: { entry: string; name: string }) {
    setJustDeleted(null);
    try {
      nodeRestored(await api.deletedRestore(entry), name);
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function showPassword(node: TreeNode) {
    try {
      const revealed = await api.revealNodePassword(node.id);
      if (!revealed) setNotice(t("app.no_password", { name: node.name }));
      else setReveal({ nodeId: node.id, nodeName: node.name, ...revealed });
    } catch (err) {
      setError(errorText(err));
    }
  }

  function copyHost(node: TreeNode) {
    if (!node.host) return;
    navigator.clipboard
      .writeText(node.host)
      .then(() => setNotice(t("app.copied", { text: node.host ?? "" })))
      .catch((err) => setError(errorText(err)));
  }

  // Properties panel under the tree: open/closed and height persist locally.
  const [panelOpen, setPanelOpen] = useState(() => localStorage.getItem("rustremote.props.open") !== "0");
  const [panelHeight, setPanelHeight] = useState(() => Number(localStorage.getItem("rustremote.props.height")) || 300);
  function togglePanel() {
    setPanelOpen((o) => {
      localStorage.setItem("rustremote.props.open", o ? "0" : "1");
      return !o;
    });
  }
  function startPanelResize(e: React.PointerEvent) {
    e.preventDefault();
    const startY = e.clientY;
    const startH = panelHeight;
    if (!panelOpen) togglePanel();
    const move = (ev: PointerEvent) => {
      const h = Math.max(120, Math.min(window.innerHeight - 220, startH + (startY - ev.clientY)));
      setPanelHeight(h);
      localStorage.setItem("rustremote.props.height", String(Math.round(h)));
    };
    const up = () => {
      setDragging(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    setDragging(true);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
  const [sidebarWidth, setSidebarWidth] = useState(() => {
    const saved = Number(localStorage.getItem("rustremote.sidebar.width"));
    return saved >= 200 && saved <= 500 ? saved : 288;
  });
  function startSidebarResize(e: React.PointerEvent) {
    e.preventDefault();
    const startX = e.clientX;
    const startW = sidebarWidth;
    const move = (ev: PointerEvent) => {
      const w = Math.max(200, Math.min(500, startW + ev.clientX - startX));
      setSidebarWidth(w);
      localStorage.setItem("rustremote.sidebar.width", String(Math.round(w)));
    };
    const up = () => {
      setDragging(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    setDragging(true);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
  // The command vault beside the terminals: open/closed and width persist locally.
  const [commandsOpen, setCommandsOpen] = useState(() => localStorage.getItem("rustremote.commands.open") === "1");
  const [commandPick, setCommandPick] = useState<{ id: string } | null>(null);
  const [commandsWidth, setCommandsWidth] = useState(() => {
    const saved = Number(localStorage.getItem("rustremote.commands.width"));
    return saved >= 260 && saved <= 700 ? saved : 340;
  });
  useEffect(() => localStorage.setItem("rustremote.commands.open", commandsOpen ? "1" : "0"), [commandsOpen]);
  // The ports of the device take the place of the command vault, with its width.
  const [portsOpen, setPortsOpen] = useState(false);
  const toggleAside = (view: "commands" | "ports") => {
    setCommandsOpen((open) => view === "commands" && !open);
    setPortsOpen((open) => view === "ports" && !open);
  };
  const closeCommands = () => {
    setCommandsOpen(false);
    setCommandPick(null);
  };
  function startCommandsResize(e: React.PointerEvent) {
    e.preventDefault();
    const startX = e.clientX;
    const startW = commandsWidth;
    const move = (ev: PointerEvent) => {
      const w = Math.max(260, Math.min(700, startW + startX - ev.clientX));
      setCommandsWidth(w);
      localStorage.setItem("rustremote.commands.width", String(Math.round(w)));
    };
    const up = () => {
      setDragging(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    setDragging(true);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
  const [sidebarOpen, setSidebarOpen] = useState(() => localStorage.getItem("rustremote.sidebar.open") !== "0");
  const [sidebarView, setSidebarView] = useState<"servers" | "tools">("servers");
  /** Bar on the left: the place that is open already closes. */
  const showSidebar = (view: "servers" | "tools") => {
    setSidebarOpen(!sidebarOpen || sidebarView !== view);
    setSidebarView(view);
  };
  const showTools = () => {
    setSidebarOpen(true);
    setSidebarView("tools");
  };
  /** The command vault takes the whole "Tools" view, where no terminal is beside it. */
  const [vaultInTools, setVaultInTools] = useState(false);
  const showVaultInTools = (on: boolean) => {
    setVaultInTools(on);
    if (on) showTools();
    else setCommandPick(null);
  };
  /** The tools themselves, also when the command vault is in their place. */
  const showToolList = () => {
    showVaultInTools(false);
    showTools();
  };
  const vaultShown = vaultInTools && sidebarOpen && sidebarView === "tools";
  const toggleVaultInTools = () => showVaultInTools(!vaultShown);
  useEffect(() => localStorage.setItem("rustremote.sidebar.open", sidebarOpen ? "1" : "0"), [sidebarOpen]);
  const [popover, setPopover] = useState<Popover | null>(null);
  const closePopover = useCallback(() => setPopover(null), []);
  const togglePopover = (kind: Popover["kind"], anchor: HTMLElement) =>
    {
    // Measured once: the tab list's button goes away when the tabs fit again.
    const { left, top, bottom } = anchor.getBoundingClientRect();
    setPopover((p) => (p?.kind === kind ? null : { kind, anchor, x: left, y: kind === "split" || kind === "workspaces" ? top - 4 : bottom + 4 }));
  };
  useEffect(() => {
    if (tabs.length === 0) setPopover((p) => (p?.kind === "tabs" ? null : p));
  }, [tabs.length]);
  // Back / forward between visited tabs.
  const [history, setHistory] = useState(EMPTY_HISTORY);
  useEffect(() => setHistory((h) => syncHistory(h, new Set(tabs.map((tb) => tb.key)), activeTab)), [tabs, activeTab]);
  function visit(step: 1 | -1) {
    // From the start page, back is the tab that was in front.
    const pos = activeTab ? history.pos + step : step < 0 ? history.pos : -1;
    const key = history.stack[pos];
    if (!key) return;
    setHistory({ ...history, pos });
    setActiveTab(key);
  }
  /** The start page: no tab in front, all of them stay open. */
  const goHome = () => {
    // Typing must not go on in the terminal that is out of view now.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    setActiveTab(null);
  };
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(() => new Set());
  // Broadcast (multi-exec): send a line, or mirror keystrokes, to several SSH tabs.
  const [broadcast, setBroadcast] = useState<BroadcastState>({
    on: false,
    scope: "all",
    mirror: false,
    text: "",
  });
  /** Tabs left switched on for the broadcast. */
  const [picks, setPicks] = useState<Picked>(null);
  const sshKeys = useMemo(() => tabs.filter((tb) => tb.protocol === "ssh").map((tb) => tb.key), [tabs]);
  useEffect(() => setPicks((prev) => withoutClosed(prev, sshKeys)), [sshKeys]);
  const toggleGroup = useCallback((id: string) => {
    setCollapsedGroups((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);
  const nodesById = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const tagNames = useMemo(() => knownTags(tree.nodes), [tree]);
  const smart = useSmartFolders(tree, hostStatus, !!status?.unlocked, setError);
  const panelNames = useMemo(
    () => [...new Set(tree.nodes.flatMap((n) => (n.panel ? [n.panel] : [])))].sort((a, b) => a.localeCompare(b)),
    [tree],
  );
  const tabGroups = useMemo(() => groupTabs(tabs, nodesById), [tabs, nodesById]);
  // The sessions are drawn in an order of their own: sorting the tabs must not touch them.
  const sessions = useMemo(() => stableOrder(tabs), [tabs]);
  const { drag: tabDrag, onPointerDown: pressTab } = useTabDrag(
    (key, group, index) => setTabs((prev) => moveInGroup(prev, group, key, index)),
    (key) => tabsRef.current.some((tb) => tb.key === key && canLeave(tb)),
    (key) => void moveToWindow(key, true),
  );
  // Selecting a tab (history, tab list, new connection) opens its collapsed group.
  const tabGroupsRef = useRef(tabGroups);
  tabGroupsRef.current = tabGroups;
  useEffect(() => {
    const group = tabGroupsRef.current.find((g) => g.tabs.some((tb) => tb.key === activeTab));
    if (group) setCollapsedGroups((prev) => (prev.has(group.id) ? new Set([...prev].filter((id) => id !== group.id)) : prev));
  }, [activeTab]);
  const panelTarget = useMemo<EditorTarget | null>(() => (selected ? { mode: "edit", id: selected } : null), [selected]);

  /**
   * Check these hosts now. `asked`: by the user, so their dots are grey until
   * the answer comes, and networks that did not answer lately are asked again.
   */
  const checkHosts = useCallback(async (nodes: TreeNode[], asked: boolean, onAnswers?: () => void) => {
    const results: Record<string, HostState> = {};
    if (nodes.length === 0) return results;
    const records = checks.current;
    const targets = new Map(nodes.map((n) => [n.id, checkTarget(n)]));
    const ids = [...targets.keys()];
    for (const node of nodes) checkStarted(records, node);
    if (asked) setHostStatus((prev) => ({ ...prev, ...Object.fromEntries(ids.map((id) => [id, "checking" as const])) }));
    // Hundreds of answers in a moment become a few redraws.
    let answers: Record<string, HostState> = {};
    let timer = 0;
    const show = () => {
      window.clearTimeout(timer);
      timer = 0;
      const now = answers;
      answers = {};
      // A lock meanwhile starts new records; its cleared dots stay cleared.
      if (records === checks.current) setHostStatus((prev) => ({ ...prev, ...now }));
      onAnswers?.();
    };
    try {
      await api.probeBatch(ids, asked, (r) => {
        if (!checkEnded(records, r.nodeId, r.state === "online", Date.now(), targets.get(r.nodeId))) return;
        results[r.nodeId] = answers[r.nodeId] = { state: r.state, latencyMs: r.latencyMs };
        if (!timer) timer = window.setTimeout(show, ids.length > 200 ? 500 : 100);
      });
    } catch {
      // Locked meanwhile or another transient error: the dots go back to grey.
    }
    show();
    checkFailed(records, ids, Date.now());
    setHostStatus((prev) => {
      const waiting = ids.filter((id) => prev[id] === "checking" && !records.get(id)?.running);
      if (waiting.length === 0) return prev;
      const next = { ...prev };
      for (const id of waiting) delete next[id];
      return next;
    });
    return results;
  }, []);

  const selectNode = useCallback(
    (id: string) => {
      setSelected(id);
      const node = tree.nodes.find((n) => n.id === id);
      // A click checks the host at once, so a dot that went red can turn green again.
      if (node && canCheck(node)) void checkHosts([node], true);
    },
    [tree, checkHosts],
  );

  // Rows deleted meanwhile do not count.
  const picked = useMemo<ReadonlySet<string>>(() => {
    const there = [...selection.picked].filter((id) => nodesById.has(id));
    return new Set(there.length > 1 ? there : []);
  }, [selection.picked, nodesById]);
  const pickedIds = useMemo(() => [...picked], [picked]);
  const clearPicked = useCallback(() => setSelection((now) => single(now.id)), []);

  const [searchText, setSearchText] = useState("");
  const searchMatches = useMemo(() => searchNodes(tree.nodes, searchText), [tree, searchText]);
  const folderCounts = useMemo(() => hostCounts(tree.nodes), [tree]);
  const health = useMemo(() => folderHealth(tree.nodes, hostStatus), [tree, hostStatus]);
  const hostTotal = useMemo(() => tree.nodes.filter((n) => !n.isFolder).length, [tree]);
  /** Show a node in the tree: expand its folders (and itself, if it is one), select it (config panel), scroll and flash. */
  const revealInTree = useCallback(
    (id: string) => {
      const byId = new Map(tree.nodes.map((n) => [n.id, n]));
      const closed: string[] = [];
      const target = byId.get(id);
      if (target?.isFolder && !target.expanded) closed.push(id);
      for (let cur = target?.parent ?? null; cur; cur = byId.get(cur)?.parent ?? null) {
        if (!byId.get(cur)?.expanded) closed.push(cur);
      }
      if (closed.length > 0) expandFolders(closed, true).catch(() => undefined);
      setSidebarOpen(true);
      setSidebarView("servers");
      selectNode(id);
      setTreeFlash((f) => ({ id, n: (f?.n ?? 0) + 1 }));
    },
    [tree, selectNode, expandFolders],
  );
  useEffect(() => {
    if (!toReveal || !tree.nodes.some((n) => n.id === toReveal)) return;
    setToReveal(null);
    revealInTree(toReveal);
  }, [toReveal, tree, revealInTree]);

  const unlocked = !!status?.unlocked;
  // Opened without the lock screen (passwordless) before a language was chosen:
  // keep the suggested one so it is not asked again.
  useEffect(() => {
    if (unlocked && settingsLoaded && language === null) void saveLanguage(detectLang());
  }, [unlocked, settingsLoaded, language, saveLanguage]);
  // The bookmarks are kept with the hosts: unreadable while the vault is locked.
  useEffect(() => {
    if (!settingsLoaded) return;
    const put = (bookmarks: AppSettings["sftp"]["bookmarks"]) => setSettings((prev) => ({ ...prev, sftp: { ...prev.sftp, bookmarks } }));
    if (unlocked) api.getSettings().then((stored) => put(stored.sftp.bookmarks)).catch((err) => setError(errorText(err)));
    else put(null);
  }, [unlocked, settingsLoaded]);
  const autoProbeMs =
    settings.general.host_check_auto && settings.general.host_status_interval_secs > 0
      ? settings.general.host_status_interval_secs * 1000
      : 0;
  /** Hosts whose rows are on screen in the tree. */
  const rowsShown = useRef<string[]>([]);
  // The rows of the quick search below the tree are on screen too.
  const found = useMemo(() => searchMatches.filter((n) => !n.isFolder).slice(0, MAX_ROWS), [searchMatches]);
  const hostsOnScreen = useCallback(() => {
    const rows = rowsShown.current.flatMap((id) => nodesById.get(id) ?? []);
    return [...new Set([...rows, ...found])].filter(canCheck);
  }, [nodesById, found]);
  /** Check the hosts on screen whose time has come; only while unlocked and the window has focus. */
  const checkDue = useCallback(() => {
    if (!unlocked || !autoProbeMs || !document.hasFocus()) return;
    void checkHosts(dueHosts(hostsOnScreen(), checks.current, autoProbeMs, Date.now()), false);
  }, [unlocked, autoProbeMs, hostsOnScreen, checkHosts]);
  const showRows = useCallback(
    (ids: string[]) => {
      rowsShown.current = ids;
      checkDue();
    },
    [checkDue],
  );
  useEffect(() => {
    if (unlocked) return;
    checks.current = new Map();
    setHostStatus({});
  }, [unlocked]);
  // Also runs when the tree changes, so new hosts are checked right away.
  useEffect(() => {
    checkDue();
    const timer = window.setInterval(checkDue, CHECK_TICK_MS);
    window.addEventListener("focus", checkDue);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", checkDue);
    };
  }, [checkDue]);
  // A green dot from this morning says nothing about now.
  useEffect(() => {
    const timer = window.setInterval(() => {
      const old = forgetOld(checks.current, Date.now());
      if (old.length === 0) return;
      setHostStatus((prev) => {
        const next = { ...prev };
        for (const id of old) delete next[id];
        return next;
      });
    }, 30_000);
    return () => window.clearInterval(timer);
  }, []);
  const refreshStatus = () => void checkHosts(hostsOnScreen().filter((n) => !checks.current.get(n.id)?.running), true);
  /** The check of a whole folder or of all hosts that is running. */
  const [checkRun, setCheckRun] = useState<{ done: number; total: number } | null>(null);
  async function checkAll(hosts: TreeNode[], name: string) {
    const nodes = hosts.filter(canCheck);
    if (nodes.length === 0 || checkRun) return;
    const records = checks.current;
    const done = () => nodes.filter((n) => !records.get(n.id)?.running).length;
    setCheckRun({ done: 0, total: nodes.length });
    const results = await checkHosts(nodes, true, () => setCheckRun({ done: done(), total: nodes.length }));
    setCheckRun(null);
    if (records !== checks.current) return;
    const sum = hostSum(nodes, results);
    // Stopped: no sum to tell.
    if (sum.online + sum.service + sum.down + sum.silent < sum.total) return;
    setNotice(`${name}: ${sumLines(sum).join(", ")}`);
  }
  /** Starts the check of these hosts, or stops the one that is running. */
  function checkItem(hosts: TreeNode[], name: string): MenuItem {
    if (checkRun) return { label: t("hostcheck.stop", { n: checkRun.done, total: checkRun.total }), run: () => void api.probeStop() };
    const nodes = hosts.filter(canCheck);
    return { label: t("hostcheck.menu"), disabled: nodes.length === 0, run: () => void checkAll(nodes, name) };
  }

  const selectedNode = tree.nodes.find((n) => n.id === selected) ?? null;
  useEffect(installEscape, []);
  const panelRef = useRef<HTMLDivElement>(null);
  // Lowest Esc layer: leave the properties panel, else close the selected folder.
  useEscape(ESC.tree, () => {
    const focused = document.activeElement as HTMLElement | null;
    if (focused && panelRef.current?.contains(focused)) {
      focused.blur();
      return;
    }
    const inTree = !focused || focused === document.body || !!focused.closest("[data-tree]");
    if (inTree && sidebarView === "servers" && picked.size > 0) {
      clearPicked();
      return;
    }
    if (!inTree || sidebarView !== "servers" || !selectedNode?.isFolder || !selectedNode.expanded) return false;
    toggleFolder(selectedNode.id, false);
  });
  // Folder choices for the panel's "Klasör" field (excluding the node itself and its subtree).
  const folderOptions = useMemo(
    () => [{ id: null, label: t("app.root_option") }, ...folderChoices(ownTree, new Set(selected ? [selected] : []))],
    [ownTree, selected],
  );
  // New hosts go into the personal tree, never into a list of the team.
  const targetFolder = selectedNode && !selectedNode.team ? (selectedNode.isFolder ? selectedNode.id : selectedNode.parent) : null;
  const active = tabs.find((t) => t.key === activeTab) ?? null;
  /** Host of the tab in front: where a question about an address starts. */
  const nodeOfActive = active?.target.kind === "node" ? active.target.id : null;
  const activeTerminal =
    active && TERMINAL_PROTOCOLS.includes(active.protocol) && active.sessionId && active.status === "connected" ? active : null;

  // What the devices are decides which tools the menus and buttons offer.
  const kindsSeen = useSyncExternalStore(onKinds, kindsVersion);
  // Recognised hosts change the answer for the same tree.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const kinds = useMemo((): ReadonlyMap<string, FoundKind> => (tree ? deviceKinds(tree) : new Map()), [tree, kindsSeen]);
  const kindOfNode = (node: TreeNode) => kinds.get(node.id)?.id ?? null;
  /** Without a single switch or firewall in the list their tools are only in the way. */
  const hasNetwork = useMemo(() => !!tree && tree.nodes.some((n) => canRun(n) && !!netKind(kinds.get(n.id)?.id)), [tree, kinds]);
  const kindOfTab = (tab: Tab): string | null =>
    tab.target.kind === "node" ? (kinds.get(tab.target.id)?.id ?? null) : (serverKind(tab.serverId) ?? nameKind(tab.title));
  /** A switch or firewall whose configuration or tables can be read. */
  const isReadable = (node: TreeNode) => canRun(node) && !!(configKind(kindOfNode(node)) ?? netKind(kindOfNode(node)));
  // Only where it can show something: not beside the terminal of a server.
  const portsFit = active?.protocol === "ssh" && active.target.kind === "node" && netKind(kindOfTab(active)) !== null;
  const portsShown = portsOpen && portsFit;

  /** Which commands come first in the command vault. */
  const commandNear = useMemo<CommandNear | null>(() => {
    if (!active) return null;
    const { title, target, serverId, protocol } = active;
    const node = target.kind === "node" ? nodesById.get(target.id) : undefined;
    const own = target.kind === "adhoc" ? target : node;
    const names = [title, serverId, own?.host ?? "", node?.name ?? "", node?.panel ?? ""];
    for (let up = node?.parent; up; up = nodesById.get(up)?.parent) names.push(nodesById.get(up)?.name ?? "");
    const rdp = protocol === "rdp";
    return { text: names.join(" "), kind: kindOfTab(active) ?? (rdp ? "windows" : null), rdp };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, nodesById, kinds]);
  /** Where it sends to. */
  const commandTarget = useMemo<CommandTarget | null>(() => {
    if (!activeTerminal || !commandNear) return null;
    const { key, title, target, protocol } = activeTerminal;
    const own = target.kind === "adhoc" ? target : nodesById.get(target.id);
    return {
      key,
      title,
      host: { host: own?.host ?? "", user: own?.username ?? "", port: String(own?.port ?? DEFAULT_PORT[protocol] ?? "") },
      text: commandNear.text,
      kind: commandNear.kind,
    };
  }, [activeTerminal, commandNear, nodesById]);

  // Live SSH tabs the broadcast can go to, not what is meant for hosts into their containers; closed or failed tabs drop out on their own.
  const broadcastTabs = useMemo(() => {
    if (!broadcast.on) return [];
    const live = (list: Tab[]) => list.filter((tb) => tb.protocol === "ssh" && !tb.target.docker && tb.sessionId && tb.status === "connected");
    if (broadcast.scope === "all") return live(tabs);
    const group = tabGroups.find((g) => g.tabs.some((tb) => tb.key === activeTab));
    if (!group) return [];
    // Ungrouped tabs are not a group: only the active one counts.
    return live(group.id ? group.tabs : group.tabs.filter((tb) => tb.key === activeTab));
  }, [broadcast.on, broadcast.scope, tabs, tabGroups, activeTab]);
  const broadcastTargets = useMemo(() => broadcastTabs.filter((tb) => isPicked(picks, tb.key)), [broadcastTabs, picks]);
  const statusTab = useMemo<StatusBarTab | null>(() => {
    if (!active) return null;
    const node = active.target.kind === "node" ? nodesById.get(active.target.id) : undefined;
    const { key, title, protocol, status: tabStatus, connectedAt, resolution, sftpSupported, weakCrypto, keyExchange } = active;
    const jump = node?.jump ? firstStop(node, nodesById) : null;
    return {
      key,
      title,
      protocol,
      status: tabStatus,
      host: (active.target.kind === "adhoc" ? active.target.host : active.target.management ? node?.managementUrl : node?.host) ?? "",
      port: protocol === "web" ? null : active.target.kind === "adhoc" ? active.target.port : (node?.port ?? null),
      line: serialLineOf(active, node),
      via: node?.jump ? (nodesById.get(node.jump)?.name ?? t("jump.gone")) : null,
      firstJump: jump && { name: jump.name, host: jump.host ?? "" },
      connectedAt,
      resolution,
      sftp: active.target.docker ? null : sftpSupported,
      sftpOpen: hasSftp(active) ? active.sftpOpen : null,
      weakCrypto,
      keyExchange,
    };
  }, [active, nodesById]);
  const broadcastRef = useRef({ broadcast, broadcastTargets });
  broadcastRef.current = { broadcast, broadcastTargets };

  const sendBroadcast = () => {
    const text = broadcast.text;
    // A line in the middle of a paste would end up between its lines.
    const busy = broadcastTargets.filter(isPasting);
    if (busy.length > 0) setNotice(t("paste.skipped", { list: busy.map((tb) => tb.title).join(", ") }));
    for (const tb of broadcastTargets) {
      if (busy.includes(tb)) continue;
      if (tb.sessionId && tb.status === "connected") void api.terminalWrite(tb.sessionId, `${text}\r`).catch(() => undefined);
    }
    setBroadcast((b) => ({ ...b, text: "" }));
  };

  /** Mirror what is typed in a broadcast tab to the other broadcast tabs. */
  const mirrorInput = useCallback((fromKey: string, data: string) => {
    const { broadcast: b, broadcastTargets: targets } = broadcastRef.current;
    if (!b.on || !b.mirror || !targets.some((tb) => tb.key === fromKey)) return;
    for (const tb of targets) {
      if (tb.key !== fromKey && tb.sessionId && tb.status === "connected" && !isPasting(tb)) void api.terminalWrite(tb.sessionId, data).catch(() => undefined);
    }
  }, []);

  /** Returns the key of the new tab, null if none was opened. */
  const openTarget = useCallback(async (target: Target, title: string, protocol: Protocol, autoSftp = false, rdpMode?: RdpMode): Promise<string | null> => {
    if (protocol === "telnet") {
      setNotice(t("app.telnet_removed", { title }));
      return null;
    }
    if (protocol === "web") {
      try {
        const opened = await api.webOpen(target);
        if (opened.mode === "external") {
          setNotice(t("app.opened_external", { title, program: opened.program }));
          return null;
        }
      } catch (err) {
        setError(errorText(err));
        return null;
      }
    }
    const key = crypto.randomUUID();
    const tab: Tab = {
      key,
      target,
      title,
      status: "connecting",
      protocol,
      sessionId: null,
      sftpOpen: SSH_PROTOCOLS.includes(protocol) && (autoSftp || protocol === "sftp"),
      sftpSupported: null,
      weakCrypto: [],
      keyExchange: null,
      serverId: "",
      log: null,
      logPath: null,
      attempt: 0,
      connectedAt: null,
      resolution: null,
      paste: null,
      watch: NOTHING_OPEN,
      stale: false,
      rdpMode,
      windowed: false,
    };
    // At once, not with the next render: a second click must find it.
    tabsRef.current = [...tabsRef.current, tab];
    setTabs((prev) => [...prev, tab]);
    setActiveTab(key);
    return key;
  }, []);

  /** Bring a tab to the front and into view, also when its group is collapsed. */
  const focusTab = useCallback((key: string) => {
    setActiveTab(key);
    if (tabsRef.current.some((tb) => tb.key === key && tb.windowed)) void api.tabWindowFocus(key).catch(() => undefined);
    const group = tabGroupsRef.current.find((g) => g.tabs.some((tb) => tb.key === key));
    if (group) setCollapsedGroups((prev) => (prev.has(group.id) ? new Set([...prev].filter((id) => id !== group.id)) : prev));
    window.setTimeout(() => document.querySelector(`[data-tab-key="${key}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" }), 50);
  }, []);

  /**
   * A list of the team may give a host another address, or a new host may want the person's
   * domain password. Before it goes there they are asked; false = do not connect.
   */
  const sameAddress = useCallback(async (node: TreeNode): Promise<boolean> => {
    if (!node.team) return true;
    try {
      const { oldAddress, firstAddress } = await api.teamHostGet(node.id);
      if (firstAddress) {
        const ok = await ask(t("team.first_use", { addr: firstAddress }), { title: node.name, kind: "warning", okLabel: t("team.first_use_accept"), cancelLabel: t("common.cancel") });
        if (ok) await api.teamAcceptAddress(node.id);
        return ok;
      }
      if (!oldAddress) return true;
      const now = node.protocol === "web" ? node.host : `${node.host}:${node.port}`;
      const ok = await ask(t("team.address_changed", { old: oldAddress, new: now ?? "" }), { title: node.name, kind: "warning", okLabel: t("team.address_accept"), cancelLabel: t("common.cancel") });
      if (ok) await api.teamAcceptAddress(node.id);
      return ok;
    } catch (err) {
      setError(errorText(err));
      return false;
    }
  }, []);

  /** Hosts whose tab is still being decided (web connections ask the backend first). */
  const opening = useRef(new Set<string>());
  /** Show a host's tab, reconnect it or open it. `another`: a second tab (SSH only). Returns whether a session was started. */
  const openNode = useCallback(
    async (node: TreeNode, options: { sftp?: boolean; another?: boolean } = {}): Promise<boolean> => {
      if (node.isFolder || opening.current.has(node.id)) return false;
      const action = openAction(tabsRef.current, node, options.another);
      if (action.kind !== "new") {
        focusTab(action.key);
        if (options.sftp) setTabs((prev) => prev.map((tb) => (tb.key === action.key ? { ...tb, sftpOpen: true } : tb)));
        if (action.kind === "focus") return false;
        if (!(await sameAddress(node))) return false;
        restartTab(action.key);
        return true;
      }
      opening.current.add(node.id);
      try {
        if (!(await sameAddress(node))) return false;
        await openTarget({ kind: "node", id: node.id }, node.name, node.protocol, options.sftp || node.sftpBadge);
      } finally {
        opening.current.delete(node.id);
      }
      return true;
    },
    // restartTab only touches setters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [openTarget, focusTab],
  );

  /** Open the management page `page` of an SSH host and remember it there. */
  async function openPage(node: TreeNode, page: string) {
    if (page !== node.management && !node.team) setTree(await api.setManagement(node.id, { value: page }));
    const key = `${node.id}/page`;
    if (opening.current.has(key)) return;
    const own = tabsRef.current.find((tb) => tb.target.kind === "node" && tb.target.management && tb.target.id === node.id);
    if (own) {
      focusTab(own.key);
      if (page !== node.management || own.stale || own.status === "closed" || own.status === "error") restartTab(own.key);
      return;
    }
    opening.current.add(key);
    try {
      await openTarget({ kind: "node", id: node.id, management: true }, t("management.tab", { title: node.name }), "web");
    } finally {
      opening.current.delete(key);
    }
  }

  /**
   * Open the tabs of a layout with their splits. Tabs that are open already are
   * used, others stay as they are. Returns how many hosts no longer exist.
   */
  async function openLayout(layout: Layout, nodes: Map<string, TreeNode>, delay: number): Promise<number> {
    const run = ++layoutRun.current;
    const wanted = filterLayout(layout, (tab) => nodes.get(tab.node)?.isFolder === false);
    const keys: (string | null)[] = [];
    const taken = new Set<string>();
    for (const entry of wanted.tabs) {
      const node = nodes.get(entry.node)!;
      const open = openTabFor(tabsRef.current, entry, taken);
      let key = open?.key ?? null;
      if (open) {
        if (entry.sftp && !open.sftpOpen) patchTab(open.key, { sftpOpen: true });
        if (open.status === "closed" || open.status === "error") restartTab(open.key);
      } else if (entry.management) {
        if (node.management) key = await openTarget({ kind: "node", id: node.id, management: true }, t("management.tab", { title: node.name }), "web");
      } else {
        key = await openTarget({ kind: "node", id: node.id }, node.name, node.protocol, entry.sftp);
      }
      // Locked meanwhile, or another layout was chosen.
      if (run !== layoutRun.current) return 0;
      keys.push(key);
      if (key) taken.add(key);
      const at = keys.length - 1;
      const split = wanted.splits.find((s) => Math.max(s.first, s.second) === at);
      const first = split && keys[split.first];
      const second = split && keys[split.second];
      // The host may have another protocol by now.
      if (first && second && [first, second].every((k) => tabsRef.current.some((tb) => tb.key === k && canSplit(tb)))) {
        setSplits((prev) => joinTabs(prev, first, second, split.direction, split.ratio));
      }
      if (!open && delay > 0 && at < wanted.tabs.length - 1) {
        await new Promise((resolve) => window.setTimeout(resolve, delay));
        if (run !== layoutRun.current) return 0;
      }
    }
    const front = (wanted.active !== null && keys[wanted.active]) || keys.filter((key) => key !== null).at(-1);
    if (front) focusTab(front);
    return layout.tabs.length - wanted.tabs.length;
  }

  async function openWorkspace(workspace: Workspace) {
    const missing = await openLayout(workspace.layout, nodesById, OPEN_ALL_DELAY_MS);
    if (missing > 0) setNotice(t("workspace.missing", { name: workspace.name, n: missing }));
  }

  /** Menu of the workspaces: open one, save the open tabs, change one. */
  function workspaceItems(): (MenuItem | "separator")[] {
    const edit = workspaces.map((workspace): MenuItem => ({ label: workspace.name, run: () => setWorkspaceEdit({ workspace }) }));
    return [
      ...workspaces.map((workspace): MenuItem => ({ label: workspace.name, hint: t("workspace.tabs", { n: workspace.layout.tabs.length }), run: () => void openWorkspace(workspace) })),
      ...(workspaces.length > 0 ? (["separator"] as const) : []),
      { label: t("workspace.save_open"), disabled: layoutNow.tabs.length === 0, run: () => setWorkspaceEdit({ workspace: null }) },
      ...(edit.length > 0 ? [{ label: t("workspace.edit"), run: () => undefined, submenu: edit }] : []),
    ];
  }

  /** The built-in client cannot talk to this server and the Windows RDP control can: the host opens with it from now on. */
  async function rememberNativeRdp(tab: Tab) {
    if (tab.target.kind !== "node" || nodesById.get(tab.target.id)?.team) return;
    try {
      const next = await api.setRdpMode(tab.target.id, "embedded_native");
      // A mode picked from the menu for this tab must not bring the failing client back on reconnect.
      patchTab(tab.key, { rdpMode: undefined });
      if (!next) return;
      setTree(next);
      setNotice(t("display.native_remembered", { title: tab.title }));
    } catch (err) {
      setError(errorText(err));
    }
  }

  /** The person wants this host without NLA from now on, and that has just worked. */
  async function rememberWithoutNla(tab: Tab) {
    if (tab.target.kind !== "node") return;
    try {
      const next = await api.setWithoutNla(tab.target.id);
      if (next) setTree(next);
    } catch (err) {
      setError(errorText(err));
    }
  }

  /**
   * Open an RDP host with a mode picked from its menu. Only this tab uses it; the saved
   * mode stays. Still one tab per host: an open tab connects again in the new mode.
   */
  async function openRdpWith(node: TreeNode, mode: RdpMode) {
    const own = tabsRef.current.find((tb) => tb.target.kind === "node" && tb.target.id === node.id && tb.protocol === "rdp");
    if (mode === "external_mstsc") {
      if (own) return openInMstsc(own);
      try {
        const program = await displayApi.openMstsc({ kind: "node", id: node.id });
        setNotice(t("app.opened_external", { title: node.name, program }));
      } catch (err) {
        // A tab asks about the certificate and starts mstsc.exe after the answer.
        if (isAppError(err) && asksForTrust(err.code)) return void (await openTarget({ kind: "node", id: node.id }, node.name, "rdp", false, mode));
        setError(errorText(err));
      }
      return;
    }
    if (!own) {
      if (opening.current.has(node.id)) return;
      opening.current.add(node.id);
      try {
        await openTarget({ kind: "node", id: node.id }, node.name, "rdp", false, mode);
      } finally {
        opening.current.delete(node.id);
      }
      return;
    }
    focusTab(own.key);
    const live = own.status === "connecting" || own.status === "connected";
    if (live && own.rdpMode === mode) return;
    if (hasTransfers([own.key], "reconnect") && !(await mayStop([own.key], "reconnect"))) return;
    restartIn(own, mode);
  }

  /** Connect an RDP tab again in another mode. */
  function restartIn(own: Tab, mode: RdpMode) {
    const withMode = (list: Tab[]) => list.map((tb): Tab => (tb.key === own.key ? { ...tb, rdpMode: mode } : tb));
    tabsRef.current = withMode(tabsRef.current);
    setTabs(withMode);
    restartTab(own.key);
  }

  function patchTab(key: string, patch: Partial<Tab>) {
    setTabs((prev) =>
      prev.map((tab) => {
        if (tab.key !== key) return tab;
        const next = { ...tab, ...patch };
        if (patch.status && patch.status !== tab.status) next.connectedAt = patch.status === "connected" ? Date.now() : null;
        return next;
      }),
    );
    if (patch.status === "connected") {
      const tab = tabsRef.current.find((tb) => tb.key === key);
      if (tab?.target.kind === "node" && tab.status !== "connected") {
        api.recentRecord(tab.target.id).then(setRecent).catch(() => undefined);
      }
    }
  }

  function tabColor(tab: Tab): string | null {
    return (tab.target.kind === "node" && nodesById.get(tab.target.id)?.color) || null;
  }

  function addressOf(tab: Tab): string {
    const at = tab.target.kind === "node" ? nodesById.get(tab.target.id) : tab.target;
    return at?.host ? (at.port ? `${at.host}:${at.port}` : at.host) : "";
  }

  /** Other tabs that get what is typed in this one. */
  const mirroredTo = (key: string) => (broadcast.on && broadcast.mirror && broadcastTargets.some((tb) => tb.key === key) ? broadcastTargets.length - 1 : 0);

  /** What the window of a tab has to know. */
  function windowTab(tab: Tab): WindowTab {
    const { title, target, status: state, sessionId, attempt, log, logPath } = tab;
    return {
      title,
      address: addressOf(tab),
      color: tabColor(tab),
      target,
      status: state,
      sessionId,
      attempt,
      log,
      logPath,
      broadcast: !broadcastTargets.includes(tab) ? "off" : broadcast.mirror ? "mirror" : "on",
      mirrored: mirroredTo(tab.key),
      watch: tab.watch,
      unsavedWarning: settings.terminal.unsaved_warning,
      lang: getLang(),
      theme: themeDef,
      look,
      advanced,
      windowTheme,
      prefs: termPrefs,
      locked,
    };
  }

  /** What a terminal reports about its tab, from this window or from its own. */
  const terminalCallbacks = (key: string): TerminalCallbacks => ({
    onStatus: (s) => patchTab(key, { status: s }),
    onSession: (sessionId) => patchTab(key, sessionId ? { sessionId } : { sessionId, logPath: null }),
    onInput: (data) => mirrorInput(key, data),
    onSftpSupport: (sftpSupported) => patchTab(key, { sftpSupported }),
    onServerId: (serverId) => {
      patchTab(key, { serverId });
      const target = tabsRef.current.find((tb) => tb.key === key)?.target;
      const node = target?.kind === "node" ? nodesById.get(target.id) : undefined;
      const kind = serverKind(serverId);
      if (node && kind) rememberKinds([{ id: node.id, host: node.host ?? "", kind }]);
    },
    onWeakCrypto: (weakCrypto) => patchTab(key, { weakCrypto }),
    onKeyExchange: (keyExchange) => patchTab(key, { keyExchange }),
    onLog: (logPath) => patchTab(key, { logPath }),
    onPaste: (paste) => patchTab(key, { paste }),
    onWatch: (watch) => patchTab(key, { watch }),
    onAddress: (address) => setSelectedAddress(address ? { key, address } : null),
  });

  /** Move the terminal of an SSH tab to a window of its own; its session goes on. `atPointer`: dropped there. */
  async function moveToWindow(key: string, atPointer = false) {
    const tab = tabsRef.current.find((tb) => tb.key === key);
    const terminal = terminals.current.get(key);
    if (!tab || !canLeave(tab) || !terminal || leaving.current.has(key)) return;
    if (terminal.busy()) return setNotice(t("paste.no_move"));
    leaving.current.add(key);
    try {
      const handover = await terminal.release();
      try {
        await api.tabWindowOpen(key, windowTitle(tab.title), windowTab(tab), handover, atPointer);
      } catch (err) {
        await terminal.resume().catch(() => undefined);
        throw err;
      }
      const now = tabsRef.current.find((tb) => tb.key === key);
      if (!now || now.attempt !== tab.attempt) {
        // Closed or connected again in the meantime.
        void api.sessionClose(handover.sessionId);
        void api.tabWindowClose(key, false);
        return;
      }
      const order = tabGroupsRef.current.flatMap((g) => g.tabs);
      const at = order.findIndex((tb) => tb.key === key);
      const here = [...order.slice(at + 1), ...order.slice(0, Math.max(at, 0)).reverse()].find((tb) => !tb.windowed);
      const next = partnerOf(splitsRef.current, key) ?? here?.key;
      setSplits((prev) => withoutTabs(prev, [key]));
      const moved = (list: Tab[]) => list.map((tb): Tab => (tb.key === key ? { ...tb, windowed: true } : tb));
      tabsRef.current = moved(tabsRef.current);
      setTabs(moved);
      if (next) setActiveTab((cur) => (cur === key ? next : cur));
    } catch (err) {
      setError(t("window.failed", { title: tab.title, error: errorText(err) }));
    } finally {
      leaving.current.delete(key);
    }
  }

  /** Ask the window of a tab for its terminal; one that hangs is closed. */
  async function takeBack(key: string) {
    if (tabsRef.current.some((tb) => tb.key === key && isPasting(tb))) {
      setNotice(t("paste.no_move"));
      return void api.tabWindowFocus(key).catch(() => undefined);
    }
    await order(key, { type: "back" }).catch(() => undefined);
    window.setTimeout(() => tabsRef.current.some((tb) => tb.key === key && tb.windowed) && void cameBack(key), BACK_LIMIT_MS);
  }

  /** The window of a tab is closing or gone: the terminal goes on here. */
  async function cameBack(key: string) {
    // Closed at once: its tab is still being moved there.
    if (leaving.current.has(key)) return void window.setTimeout(() => void cameBack(key), 100);
    const left = await api.tabWindowTake(key).catch(() => null);
    const tab = tabsRef.current.find((tb) => tb.key === key);
    if (!tab?.windowed) return;
    const running = tab.sessionId && (tab.status === "connected" || tab.status === "closed") ? bareHandover(tab.sessionId, tab.status === "closed", tab.watch) : null;
    const handover = left ?? running;
    // Without a session, for example during the login, the tab connects again.
    if (handover) handovers.current.set(key, handover);
    const moved = (list: Tab[]) => list.map((tb): Tab => (tb.key === key ? { ...tb, windowed: false } : tb));
    tabsRef.current = moved(tabsRef.current);
    setTabs(moved);
    setActiveTab(key);
    void api.tabWindowClose(key, true).catch(() => undefined);
  }

  function fromTab(message: FromTab) {
    const { key } = message;
    if (message.type === "sent") return answered(message.id, message.result);
    // The host's login is in the vault.
    if (locked && message.type === "reconnect") return;
    if (message.type === "active") {
      lastActivity.current = Date.now();
      return;
    }
    if (message.type === "tree") {
      api.treeLoad().then(loginStored).catch(() => undefined);
      return;
    }
    if (message.type === "reconnect") {
      const tab = tabsRef.current.find((tb) => tb.key === key);
      if (tab) void reconnectTab(tab);
      return;
    }
    (terminalCallbacks(key)[message.type] as (value: unknown) => void)(message.value);
  }
  const windowEvents = useRef({ fromTab, cameBack });
  windowEvents.current = { fromTab, cameBack };
  useEffect(() => {
    const stopReports = onReport((message) => windowEvents.current.fromTab(message));
    const back = listenHere<string>(BACK_EVENT, (key) => void windowEvents.current.cameBack(key));
    return () => {
      stopReports();
      back.stop();
    };
  }, []);
  // A closed tab takes its window along.
  const inWindows = useRef(new Map<string, string | null>());
  useEffect(() => {
    const open = new Set(tabs.map((tb) => tb.key));
    for (const [key, sessionId] of inWindows.current) {
      if (open.has(key)) continue;
      if (sessionId) void api.sessionClose(sessionId).catch(() => undefined);
      void api.tabWindowClose(key, false).catch(() => undefined);
    }
    inWindows.current = new Map(tabs.flatMap((tb) => (tb.windowed ? [[tb.key, tb.sessionId]] : [])));
  }, [tabs]);

  function toggleFavorite(node: TreeNode) {
    if (node.team) api.teamSetPrefs(node.id, { favorite: !node.isFavorite }).then(setTeam).catch((err) => setError(errorText(err)));
    else void run(() => api.setFavorite(node.id, !node.isFavorite));
  }

  /** `focus`: tab to show if the active one is among the closed. */
  async function closeTabs(keys: string[], focus?: string) {
    const open = openTexts(tabsRef.current.filter((tb) => keys.includes(tb.key)));
    if (open && !(await ask(open, { title: "RustRemote", kind: "warning", okLabel: t("transfer.close_anyway"), cancelLabel: t("common.cancel") }))) return;
    if (hasTransfers(keys, "tab") && !(await mayStop(keys, "tab"))) return;
    const gone = new Set(keys);
    const shownWith = splitsRef.current;
    /** The other terminal of the split stays in view. */
    const beside = (key: string) => {
      const other = partnerOf(shownWith, key);
      return other && !gone.has(other) ? other : null;
    };
    setSplits((prev) => withoutTabs(prev, keys));
    setTabs((prev) => {
      const next = prev.filter((t) => !gone.has(t.key));
      setActiveTab((cur) => (cur && gone.has(cur) ? (focus ?? beside(cur) ?? next.at(-1)?.key ?? null) : cur));
      return next;
    });
  }

  function closeTab(key: string) {
    void closeTabs([key]);
  }

  function join(first: string, second: string, direction: SplitDirection) {
    setSplits((prev) => joinTabs(prev, first, second, direction));
  }

  /** Show two open tabs together. */
  function splitTabs(tab: Tab, other: Tab, direction: SplitDirection) {
    join(tab.key, other.key, direction);
    setActiveTab((now) => (now === other.key ? now : tab.key));
  }

  /** A second session of the tab's host in the other half. */
  async function splitWithNew(tab: Tab, direction: SplitDirection) {
    const key = await openTarget(tab.target, tab.title, tab.protocol);
    if (key) join(tab.key, key, direction);
  }

  /** A host from the tree next to the active terminal: its open tab, or a new one. */
  async function openBeside(node: TreeNode, beside: Tab, direction: SplitDirection) {
    const action = openAction(tabsRef.current, node);
    if (action.kind === "new" || action.key === beside.key) {
      const key = await openTarget({ kind: "node", id: node.id }, node.name, node.protocol, node.sftpBadge);
      if (key) join(beside.key, key, direction);
      return;
    }
    join(beside.key, action.key, direction);
    focusTab(action.key);
    if (action.kind === "reconnect") restartTab(action.key);
  }

  const endSplit = (key: string) => setSplits((prev) => withoutTabs(prev, [key]));

  /** Menu entries about the split of a terminal tab. */
  function splitItems(tab: Tab): (MenuItem | "separator")[] {
    const split = splitOf(splits, tab.key);
    if (split) {
      const other = partnerOf(splits, tab.key);
      return [
        { label: t(split.direction === "row" ? "split.to_column" : "split.to_row"), run: () => setSplits((prev) => changeSplit(prev, tab.key, turned)) },
        { label: t("split.swap"), run: () => setSplits((prev) => changeSplit(prev, tab.key, swapped)) },
        { label: t("split.other_pane"), hint: "Ctrl+Shift+E", disabled: tab.key !== activeTab, run: () => setActiveTab(other) },
        { label: t("split.end"), run: () => endSplit(tab.key) },
      ];
    }
    const partners = (direction: SplitDirection): (MenuItem | "separator")[] => {
      const others = tabGroups.flatMap((g) =>
        g.tabs.filter((tb) => tb.key !== tab.key && canSplit(tb)).map((tb) => ({ label: tb.title, hint: g.label || undefined, run: () => splitTabs(tab, tb, direction) })),
      );
      // A serial port can be open only once.
      if (tab.protocol === "serial") return others;
      const fresh: MenuItem = { label: t("split.new_session", { title: tab.title }), run: () => void splitWithNew(tab, direction) };
      return others.length > 0 ? [...others, "separator", fresh] : [fresh];
    };
    const show = (direction: SplitDirection): MenuItem => {
      const submenu = partners(direction);
      return { label: t(`split.${direction}`), disabled: submenu.length === 0, run: () => undefined, submenu };
    };
    return [show("row"), show("column")];
  }

  /** Menu entries about the window of an SSH tab. */
  function windowItems(tab: Tab): MenuItem[] {
    if (tab.protocol !== "ssh") return [];
    if (!tab.windowed) return [{ label: t("window.move"), disabled: !canLeave(tab), run: () => void moveToWindow(tab.key) }];
    return [
      { label: t("window.to_front"), run: () => focusTab(tab.key) },
      { label: t("window.back"), run: () => void takeBack(tab.key) },
    ];
  }

  function startSplitResize(e: React.PointerEvent, split: Split) {
    const area = e.currentTarget.parentElement?.getBoundingClientRect();
    if (e.button !== 0 || !area) return;
    e.preventDefault();
    const right = commandsOpen || portsShown ? commandsWidth : 0;
    const move = (ev: PointerEvent) => {
      const ratio = split.direction === "row" ? ratioAt(ev.clientX - area.left, area.width - right) : ratioAt(ev.clientY - area.top, area.height);
      setSplits((prev) => changeSplit(prev, split.first, (now) => ({ ...now, ratio })));
    };
    const up = () => {
      setDragging(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    setDragging(true);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  /** The SFTP panel of a tab; its transfers go on without it. */
  function toggleSftp(tab: Tab) {
    patchTab(tab.key, { sftpOpen: !tab.sftpOpen });
  }

  /** Session logging of this tab only, from now on. */
  async function sendBreak(tab: Tab) {
    if (!tab.sessionId) return;
    try {
      await api.serialBreak(tab.sessionId);
    } catch (err) {
      setError(errorText(err));
    }
    // The next key is for the device, not for the button.
    focusPane(tab.key);
  }

  async function toggleLog(tab: Tab) {
    if (!tab.sessionId) return;
    const on = tab.logPath === null;
    try {
      const logPath = await api.terminalSetLog(tab.sessionId, on);
      patchTab(tab.key, { log: on, logPath });
      if (!on && tab.logPath) setNotice(t("log.saved", { title: tab.title, path: tab.logPath }));
    } catch (err) {
      // A file that could not be closed is no longer written to either.
      if (!on) patchTab(tab.key, { log: on, logPath: null });
      setNotice(t("log.toggle_failed", { title: tab.title, error: errorText(err) }));
    }
  }

  /** New session in the same tab; RDP picks up the current canvas size. */
  function restartTab(key: string) {
    const restart = (list: Tab[]) =>
      list.map((tb): Tab =>
        tb.key === key
          ? { ...tb, attempt: tb.attempt + 1, status: "connecting", sessionId: null, sftpSupported: null, weakCrypto: [], keyExchange: null, logPath: null, connectedAt: null, resolution: null, paste: null, stale: false }
          : tb,
      );
    tabsRef.current = restart(tabsRef.current);
    setTabs(restart);
  }

  /** A login typed at the connect prompt was stored: `next` is the personal tree. */
  function loginStored(next: Tree) {
    setTree(next);
    if (hasTeam) api.teamState().then(setTeam).catch((err) => setError(errorText(err)));
  }

  async function reconnectTab(tab: Tab) {
    const node = tab.target.kind === "node" ? nodesById.get(tab.target.id) : undefined;
    if (node && !(await sameAddress(node))) return;
    if (hasTransfers([tab.key], "reconnect") && !(await mayStop([tab.key], "reconnect"))) return;
    restartTab(tab.key);
    setActiveTab(tab.key);
  }

  /** After a save: tabs of that host (or of the folder's hosts) still run with the old settings. */
  function markStale(id: string) {
    const affected = (tab: Tab) => {
      for (let cur = tab.target.kind === "node" ? tab.target.id : null; cur; cur = nodesById.get(cur)?.parent ?? null) if (cur === id) return true;
      return false;
    };
    setTabs((prev) => prev.map((tb) => (affected(tb) ? { ...tb, stale: true } : tb)));
  }

  /** Several hosts were changed: show how many, with a way back. */
  function bulkSaved(next: Tree, summary: BulkSummary, ids: string[]) {
    setTree(next);
    for (const id of summary.moved > 0 ? ids : summary.changed) markStale(id);
    const did = [
      summary.changed.length > 0 && t("bulk.did_change", { n: summary.changed.length }),
      summary.moved > 0 && t("bulk.did_move", { n: summary.moved }),
    ].filter(Boolean);
    if (did.length === 0) return;
    setNotice(null);
    setBulkDone(did.join(", "));
  }

  function moveNodes(ids: string[], parent: string | null, index: number | null) {
    const list = nodesById.get(ids[0]!)?.team;
    if (list) {
      const before = dropBefore(nodesById.get(parent ?? "")?.children ?? [], index, ids);
      if (parent) runTeam(() => api.teamNodesMove(list, ids, parent, before));
      return;
    }
    if (ids.length === 1) void run(() => api.move(ids[0]!, parent, index));
    else
      api
        .bulkEdit(ids, { fields: [], settings: {}, icon: null, port: null, move_to: { parent, index } })
        .then((saved) => bulkSaved(saved.tree, saved.summary, ids))
        .catch((err) => setError(errorText(err)));
  }

  async function undoBulk() {
    setBulkDone(null);
    try {
      const undone = await api.bulkUndo();
      setTree(undone.tree);
      setNotice(t("bulk.undone", { n: undone.restored }));
    } catch (err) {
      setError(errorText(err));
    }
  }

  /** Its password must not go to another program. */
  const usesSharedLogin = (tab: Tab) => tab.target.kind === "node" && !!nodesById.get(tab.target.id)?.sharedLogin;

  /** The tab closes: its automatic reconnect would throw the mstsc session out again. */
  async function openInMstsc(tab: Tab) {
    if (!(await mayStop([tab.key], "tab"))) return;
    try {
      const program = await displayApi.openMstsc(tab.target);
      closeTab(tab.key);
      setOpenedOutside((now) => [...now, tab]);
      setNotice(t("app.opened_external", { title: tab.title, program }));
    } catch (err) {
      if (isAppError(err) && asksForTrust(err.code)) return restartIn(tab, "external_mstsc");
      setError(errorText(err));
    }
  }

  useEffect(() => {
    onMonitorNews(setNotice);
    return () => onMonitorNews(null);
  }, []);

  /** Watch these hosts too, together with those already in the list. */
  async function watch(targets: MonitorTarget[]) {
    const old = monitorNow();
    // The record of an ended monitoring is only in memory.
    if (old && !old.running && old.rows.some((row) => row.outages.length > 0)) {
      const ok = await ask(t("monitor.replace_confirm"), { title: "RustRemote", kind: "warning", okLabel: t("monitor.replace"), cancelLabel: t("common.cancel") });
      if (!ok) return setNetTool({ kind: "monitor" });
    }
    // An ended list starts again with all its hosts, not only with the new ones.
    startMonitor([...(old && !old.running ? old.rows.map((row) => row.target) : []), ...targets]);
    setNetTool({ kind: "monitor" });
  }

  /** Hosts that can be watched, for the live watch and its search. */
  const watchTargets = (hosts: TreeNode[]): MonitorTarget[] => hosts.filter(canCheck).map(({ id, name, protocol, host, port }) => ({ id, name, protocol, host: host!, port }));

  function watchItem(hosts: TreeNode[]): MenuItem {
    const targets = watchTargets(hosts);
    return { label: t("monitor.menu"), disabled: targets.length === 0, run: () => void watch(targets) };
  }

  function openPortTest(title: string, host: string, port: number | null, protocol: Protocol, near: string | null) {
    setPortTest({ title, ...servicePort(host, port, protocol), near });
  }

  /** After a port test that timed out: ask a firewall about that port. */
  function askFirewall(destination: string, port: number) {
    setPortTest(null);
    setFirewallQuery({ id: null, destination, port, near: portTest?.near });
  }

  const sharePath = (host: string, share: string) => `\\\\${host}${share && `\\${share}`}`;

  /** Open a share in File Explorer; asks for a login when none is stored or the stored one is refused. */
  async function openShare(at: ShareHost, share: string) {
    const progress = t("smb.opening", { path: sharePath(at.host, share) });
    setNotice(progress);
    setError(null);
    try {
      const result = await api.smbOpenShare(at.target, share, null);
      setNotice((n) => (n === progress ? null : n));
      if (result.status === "opened") {
        if (result.elevated) setNotice(t("smb.elevated"));
      } else if (restoredRef.current) {
        // Not after the vault was locked meanwhile.
        setShareLogin({ ...at, share, username: result.username ?? "", domain: result.domain ?? "" });
      }
    } catch (err) {
      setNotice((n) => (n === progress ? null : n));
      setError(errorText(err));
      if (isAppError(err) && err.code === "smb_logon" && restoredRef.current) setShareLogin({ ...at, share, username: "", domain: "" });
    }
  }

  /** Throws on failure; the login window shows the error and stays open. */
  async function loginToShare(at: ShareHost, share: string, creds: SmbCredentials) {
    const result = await api.smbOpenShare(at.target, share, creds);
    setShareLogin(null);
    setError(null);
    if (result.status === "opened" && result.elevated) setNotice(t("smb.elevated"));
  }

  async function closeShares(at: ShareHost) {
    try {
      const { closed, kept } = await api.smbDisconnectHost(at.host);
      if (kept.length > 0) setNotice(t("smb.kept", { host: at.host, list: kept.join(", ") }));
      else setNotice(t(closed > 0 ? "smb.closed" : "smb.none_open", { host: at.host }));
    } catch (err) {
      setError(errorText(err));
    }
  }

  /**
   * Hosts with a session, whose shares can be used: nothing is sent to port 445
   * of a host before the person has connected to it.
   */
  const smbHosts: SmbHost[] = (() => {
    const found = new Map<string, SmbHost>();
    const add = (target: Target, title: string, protocol: Protocol) => {
      const address = target.kind === "node" ? nodesById.get(target.id)?.host : target.host;
      if (!smbShares || !address || !sharesFiles(protocol)) return;
      const key = servicePort(address, null, protocol).host.toLowerCase();
      if (key && !found.has(key)) found.set(key, { key, title, target });
    };
    for (const tab of tabs) if (tab.status === "connected" && !(tab.target.kind === "node" && tab.target.management)) add(tab.target, tab.title, tab.protocol);
    for (const { target, title } of openedOutside) add(target, title, "rdp");
    return [...found.values()];
  })();

  /** "Open in File Explorer" with its submenu; nothing for SSH hosts and where it is not available. */
  function shareItems(target: Target, title: string, address: string | null | undefined, protocol: Protocol): MenuItem[] {
    if (!smbShares || !sharesFiles(protocol)) return [];
    const at: ShareHost = { target, title, host: address ? servicePort(address, null, protocol).host : "" };
    const key = at.host.toLowerCase();
    const connected = smbHosts.some((host) => host.key === key);
    const open = (label: string, share: string, disabled = !connected): MenuItem => ({ label, hint: sharePath(at.host, share), disabled, run: () => void openShare(at, share) });
    return [
      {
        label: t("smb.menu"),
        disabled: !at.host,
        run: () => undefined,
        submenu: [
          ...(connected ? [] : [{ label: t("smb.connect_first"), disabled: true, run: () => undefined }, "separator" as const]),
          { label: t("smbcopy.menu"), disabled: !connected, run: () => setNetTool({ kind: "smb", host: key }) },
          "separator",
          open("C$", "c$"),
          open("D$", "d$"),
          open("ADMIN$", "ADMIN$"),
          // Encryption is asked for share by share.
          open(t("smb.all_shares"), "", !connected || settings.smb.require_encryption),
          { label: t("smb.custom"), disabled: !connected, run: () => setShareName(at) },
          "separator",
          { label: t("smb.disconnect"), run: () => void closeShares(at) },
        ],
      },
    ];
  }

  /** Page an SSH host has, or probably has. */
  const likelyPage = (node: TreeNode): string | null => node.management ?? (node.team ? null : (pageKind(kindOfNode(node)) ?? guessPage(node)));

  /** The import window for the vCenter, ESXi, Prism or Proxmox VE behind a host. */
  function importStart(node: TreeNode | null | undefined): { source: VirtualSource; address: string } | null {
    // The machines go into the user's own list, so a team host does not offer it.
    if (!node?.host || node.team) return null;
    const source = node.protocol === "web" ? sourceOfPage(guessWebPage(node)) : SSH_PROTOCOLS.includes(node.protocol) ? sourceOfPage(likelyPage(node)) : null;
    return source && { source, address: startAddress(source, node.host) };
  }

  function importItem(node: TreeNode): MenuItem[] {
    const start = importStart(node);
    return start ? [{ label: t(`virtual.menu.${start.source}`), run: () => setImportAt(start) }] : [];
  }

  /** Management page of an SSH host, the remembered or likely one first. `likely`: this host probably has one. */
  function pageItem(node: TreeNode): { item: MenuItem; likely: boolean } | null {
    if (!SSH_PROTOCOLS.includes(node.protocol) || !node.host) return null;
    const open = (page: string) => () => void openPage(node, page).catch((err) => setError(errorText(err)));
    const likely = likelyPage(node);
    const first: MenuItem[] = [];
    if (likely) {
      const known = pageText(likely);
      first.push({ label: t("management.open", { name: known?.label ?? likely }), hint: known?.at, run: open(likely) });
    }
    // The page of a team host comes from its list.
    if (node.team) return first[0] ? { item: first[0], likely: true } : null;
    first.push(...importItem(node));
    const rest: (MenuItem | "separator")[] = [
      ...first,
      ...(first.length > 0 ? ["separator" as const] : []),
      ...PAGES.filter((page) => page.id !== likely).map((page): MenuItem => ({ label: page.label, hint: page.at, run: open(page.id) })),
      { label: t("management.other"), checked: !!node.management && !isKnownPage(node.management), run: () => setPageOf(node) },
    ];
    if (node.ownManagement) {
      const forget = () => void api.setManagement(node.id, "inherit").then(setTree).catch((err) => setError(errorText(err)));
      rest.push("separator", { label: t("management.forget"), run: forget });
    }
    return { item: submenu(t("management.menu"), rest), likely: !!likely };
  }

  const submenu = (label: string, items: (MenuItem | "separator")[]): MenuItem => ({ label, run: () => undefined, submenu: items });

  async function runTool(name: string, start: () => Promise<void>) {
    try {
      await start();
      setError(null);
    } catch (err) {
      // "No" to the administrator question of Windows.
      if (!isAppError(err) || err.code !== "cancelled") setError(`${name}: ${errorText(err)}`);
    }
  }

  /** "Tools" with its submenu: port test, trace, the user's own programs and what else helps with this host. */
  function toolItem(at: { target: Target; title: string; host: string | null | undefined; port: number | null; protocol: Protocol; node?: TreeNode }): MenuItem {
    const { target, title, host, port, protocol, node } = at;
    const entry = (label: string, start: () => Promise<void>): MenuItem => ({ label, disabled: !host, run: () => void runTool(label, start) });
    const page = node && pageItem(node);
    return submenu(t("menu.tools"), [
      { label: t("menu.port_test"), disabled: !host, run: () => host && openPortTest(title, host, port, protocol, node?.id ?? null) },
      { label: t("trace.title"), advanced: true, disabled: !host, run: () => host && setNetTool({ kind: "trace", target: { id: node?.id ?? title, name: title, protocol, host, port } }) },
      ...(node && canRun(node) ? [{ label: t("tunnel.menu"), advanced: true, run: () => setNetTool({ kind: "tunnel", host: node.id }) }] : []),
      ...whereItems(host, node?.id ?? null),
      ...(TERMINAL_PROTOCOLS.includes(protocol) || protocol === "sftp" ? [logsItem(host, node?.name)] : []),
      ...(page && !page.likely ? [{ ...page.item, advanced: true }] : []),
      ...(node && withDocker.has(node.id) ? [] : dockerItem(target, title, node).map((item) => ({ ...item, advanced: true }))),
      ...linuxItem(target, title, node),
      ...windowsItem(target, title, node),
      "separator",
      ...tools.map((tool) => entry(tool.name, () => api.toolRun(tool.id, target))),
      { label: t(tools.length > 0 ? "tools.edit" : "tools.add_first"), advanced: tools.length === 0, run: () => setToolsOpen(true) },
    ]);
  }

  /** The host that Docker is asked on. */
  async function openDocker(start: DockerStart) {
    const node = start.target.kind === "node" ? nodesById.get(start.target.id) : undefined;
    if (!node || (await sameAddress(node))) setDocker((now) => (now && dockerKey(now) === dockerKey(start) ? now : start));
  }

  /** "Docker…" of an SSH host; switches, firewalls and the like have none. */
  function dockerItem(target: Target, title: string, node?: TreeNode): MenuItem[] {
    const { host, protocol } = target.kind === "adhoc" ? target : (node ?? { host: null, protocol: "web" as Protocol });
    if (!host || !SSH_PROTOCOLS.includes(protocol) || !mayHaveDocker(node ? kindOfNode(node) : nameKind(title))) return [];
    const { docker: _, ...own } = target;
    return [{ label: t("docker.menu"), run: () => void openDocker({ target: own, title: node?.name ?? title, address: host }) }];
  }

  /** "Services and logs…" of an SSH host; switches, firewalls and the like have none. */
  function linuxItem(target: Target, title: string, node?: TreeNode): MenuItem[] {
    const { host, protocol } = target.kind === "adhoc" ? target : (node ?? { host: null, protocol: "web" as Protocol });
    if (!host || !SSH_PROTOCOLS.includes(protocol) || !mayBeLinux(node ? kindOfNode(node) : nameKind(title))) return [];
    const { docker: _, ...own } = target;
    const open = async () => {
      if (!node || (await sameAddress(node))) setLinuxServices({ target: own, title: node?.name ?? title, address: host });
    };
    return [{ label: t("linsrv.menu"), advanced: true, run: () => void open() }];
  }

  /** "Services and events…" of a host that is, or may be, a Windows server. Only on Windows. */
  function windowsItem(target: Target, title: string, node?: TreeNode): MenuItem[] {
    const { host, protocol } = target.kind === "adhoc" ? target : (node ?? { host: null, protocol: "web" as Protocol });
    if (!smbAvailable || !host || !mayBeWindows(node ? kindOfNode(node) : nameKind(title), protocol)) return [];
    const open = async () => {
      if (!node || (await sameAddress(node))) setWindowsServer({ target, title: node?.name ?? title, address: servicePort(host, null, protocol).host });
    };
    return [{ label: t("winsrv.menu"), advanced: true, run: () => void open() }];
  }

  const logsItem = (host: string | null | undefined, name: string | undefined): MenuItem => ({
    label: t("logs.menu"),
    disabled: !host,
    run: () => host && setSessionLogs({ owner: { host, name } }),
  });

  /** "Where is it plugged in?", as long as there are switches to ask. `near`: only the devices of its place are asked. */
  function whereItems(address: string | null | undefined, near: string | null): MenuItem[] {
    if (!address || !isIp(address) || !hasNetwork) return [];
    return [{ label: t("where.menu"), advanced: true, run: () => setNetWhere({ query: address, near }) }];
  }

  /** Connections in a folder and its subfolders, in tree order. */
  function connectionsIn(folder: TreeNode): TreeNode[] {
    return folder.children.flatMap((id) => {
      const node = nodesById.get(id);
      if (!node) return [];
      return node.isFolder ? connectionsIn(node) : [node];
    });
  }

  /** "Colour" with its submenu, for a folder or host. */
  function colorItem(node: TreeNode): MenuItem {
    const own = node.ownColor ? node.color : undefined;
    if (node.team) {
      // Only on this computer. The list itself has no colours, so there is nothing to choose between "none" and "from above".
      const mark = (color: string) => () => void api.teamSetPrefs(node.id, { color }).then(setTeam).catch((err) => setError(errorText(err)));
      return {
        label: t("color.label"),
        run: () => undefined,
        submenu: [...COLOR_NAMES.map((name) => ({ label: t(`color.${name}`), swatch: name, checked: own === name, run: mark(name) })), "separator", { label: t("color.none"), swatch: null, checked: !own, run: mark("") }],
      };
    }
    const set = (color: Inh<string | null>) => () => void api.setColor(node.id, color).then(setTree).catch((err) => setError(errorText(err)));
    return {
      label: t("color.label"),
      run: () => undefined,
      submenu: [
        ...COLOR_NAMES.map((name) => ({ label: t(`color.${name}`), swatch: name, checked: own === name, run: set({ value: name }) })),
        "separator",
        { label: t("color.none"), swatch: null, checked: own === null, run: set({ value: null }) },
        { label: t("color.inherit"), checked: !node.ownColor, run: set("inherit") },
      ],
    };
  }

  /** "Tags" with its submenu: a click adds or removes a known tag. */
  function tagItem(node: TreeNode): MenuItem {
    const set = (tags: string[]) => () => void api.setTags(node.id, tags).then(setTree).catch((err) => setError(errorText(err)));
    const known = tagNames.slice(0, MENU_TAGS).map((tag): MenuItem => {
      const own = hasTag(node.ownTags, tag);
      return {
        label: tag,
        checked: hasTag(node.tags, tag),
        // Comes from a folder above.
        disabled: !own && hasTag(node.tags, tag),
        run: set(own ? node.ownTags.filter((other) => !hasTag([tag], other)) : [...node.ownTags, tag]),
      };
    });
    return {
      label: t("tags.label"),
      advanced: known.length === 0,
      run: () => undefined,
      submenu: [...known, ...(known.length > 0 ? ["separator" as const] : []), { label: t("tags.edit"), run: () => setTagsOf(node) }],
    };
  }

  /** Tools for all switches and firewalls. Searching and auditing the backups are pages of the backup window. */
  function networkItems(ids: string[]): (MenuItem | "separator")[] {
    if (ids.length > 0) return manyItems(ids);
    return [
      { label: t("where.main_menu"), run: () => setNetWhere({}) },
      { label: t("config.main_menu"), run: () => setConfigBackup({ ids }) },
      ...readingItems(ids),
    ];
  }

  const readingItems = (ids: string[]): MenuItem[] => [
    { label: t("check.menu"), run: () => setDeviceRead({ show: "check", ids }) },
    { label: t("inv.menu"), run: () => setDeviceRead({ show: "inventory", ids }) },
  ];

  /** Folders stand for the hosts in them. */
  const manyItems = (ids: string[]): MenuItem[] => [
    { label: t("config.menu_many"), run: () => setConfigBackup({ ids }) },
    ...readingItems(ids),
    { label: t("where.menu_many"), run: () => setNetWhere({ ids }) },
  ];

  /** What this one device can do; nothing for a server or a host nobody knows. */
  function deviceItems(node: TreeNode): MenuItem[] {
    if (!canRun(node)) return [];
    const ids = [node.id];
    return [
      ...(netKind(kindOfNode(node)) ? [{ label: t("ports.menu"), run: () => setPortsOf(node.id) }] : []),
      ...(configKind(kindOfNode(node)) ? [{ label: t("config.menu"), run: () => setConfigBackup({ ids, stored: true }) }, ...readingItems(ids)] : []),
      ...firewallItems(node),
    ];
  }

  const oneNetworkItem = (node: TreeNode): MenuItem[] => {
    const items = deviceItems(node);
    return items.length > 0 ? [{ ...submenu(t("net.menu_one"), items), advanced: true }] : [];
  };
  const networkItem = (ids: string[], hosts: TreeNode[]): MenuItem[] => (hosts.some(isReadable) ? [{ ...submenu(t("net.menu"), manyItems(ids)), advanced: true }] : []);

  function smartMenuItems({ folder, hosts }: SmartView): (MenuItem | "separator")[] {
    const remove = async () => {
      if (!(await confirmDelete(t("smart.delete_confirm", { name: folder.name })))) return;
      api.smartFolderDelete(folder.id).then(smart.setList).catch((err) => setError(errorText(err)));
    };
    return [
      { label: t("menu.open_all"), disabled: hosts.length === 0, run: () => void openAll(hosts, folder.name) },
      { label: t("run.menu"), advanced: true, disabled: !hosts.some(canRun), run: () => setBulkCommand({ ids: hosts.map((h) => h.id) }) },
      ...networkItem(hosts.map((h) => h.id), hosts),
      watchItem(hosts),
      {
        label: t("smart.select_all"),
        disabled: hosts.length === 0,
        run: () => setSelection(hosts.length > 1 ? { id: hosts[0]!.id, picked: new Set(hosts.map((h) => h.id)), anchor: null } : single(hosts[0]!.id)),
      },
      "separator",
      { label: t("menu.edit"), run: () => setSmartEdit({ folder }) },
      { label: t("menu.delete"), danger: true, run: () => void remove() },
    ];
  }

  async function openAll(nodes: TreeNode[], name: string) {
    const ok = await ask(t("app.open_all_confirm", { n: nodes.length, name }), {
      title: "RustRemote",
      kind: "info",
      okLabel: t("menu.open_all"),
      cancelLabel: t("common.cancel"),
    });
    if (!ok) return;
    for (const node of nodes) {
      // Cleared by lock(): stop opening tabs behind the lock screen.
      if (!restoredRef.current) return;
      if (await openNode(node)) await new Promise((resolve) => window.setTimeout(resolve, OPEN_ALL_DELAY_MS));
    }
  }

  /** Only on firewalls; for the others there is Ctrl+K. */
  function firewallItems(node: TreeNode): MenuItem[] {
    const kind = configKind(kindOfNode(node));
    const items: MenuItem[] = [];
    if (FIREWALL_KINDS.some((k) => k === kind)) items.push({ label: t("fw.menu"), run: () => setFirewallQuery({ id: node.id }) });
    if (kind === "fortigate") items.push({ label: t("cap.menu"), run: () => setPacketCapture({ id: node.id }) });
    return items;
  }

  function tabMenuItems(tab: Tab): (MenuItem | "separator")[] {
    const keys = tabGroups.flatMap((g) => g.tabs.map((tb) => tb.key));
    const at = keys.indexOf(tab.key);
    const node = tab.target.kind === "node" ? nodesById.get(tab.target.id) : undefined;
    const page = tab.target.kind === "node" && tab.target.management;
    const place = tab.target.kind === "node" ? node : tab.target;
    const host = page ? node?.managementUrl : place?.host;
    const items: (MenuItem | "separator")[] = [{ label: t("tabmenu.reconnect"), run: () => void reconnectTab(tab) }];
    if (tab.protocol === "rdp" && nativeRdp && !node?.sharedLogin) items.push({ label: t("tabmenu.mstsc"), run: () => void openInMstsc(tab) });
    const port = page ? null : place?.port;
    if (host && onNetwork(tab.protocol)) {
      const target = { id: tab.target.kind === "node" && !page ? tab.target.id : `tab ${tab.protocol} ${host} ${port ?? ""}`, name: tab.title, protocol: tab.protocol, host, port: port ?? null };
      items.push({ label: t("monitor.menu"), run: () => void watch([target]) });
    }
    if (!page) items.push(...shareItems(tab.target, tab.title, host, tab.protocol));
    if (tab.protocol === "serial") {
      items.push({ label: t("serial.break"), disabled: tab.status !== "connected" || !tab.sessionId, run: () => void sendBreak(tab) });
    }
    if (SSH_PROTOCOLS.includes(tab.protocol) && !tab.target.docker) {
      items.push({
        label: t(sftpShown(tab) ? "tabmenu.sftp_close" : "tabmenu.sftp_open"),
        hint: tab.key === activeTab ? "Ctrl+Shift+S" : undefined,
        disabled: !hasSftp(tab),
        run: () => {
          setActiveTab(tab.key);
          toggleSftp(tab);
        },
      });
    }
    if (TERMINAL_PROTOCOLS.includes(tab.protocol)) {
      items.push({
        label: t(tab.logPath ? "tabmenu.log_stop" : "tabmenu.log_start"),
        disabled: tab.status !== "connected" || !tab.sessionId,
        run: () => void toggleLog(tab),
      });
    }
    if (broadcastTabs.includes(tab)) {
      items.push({ label: t(isPicked(picks, tab.key) ? "broadcast.leave_out" : "broadcast.take_in"), run: () => setPicks((prev) => togglePick(prev, tab.key, sshKeys)) });
    }
    items.push(...windowItems(tab));
    if (canSplit(tab)) {
      items.push(submenu(t("split.menu"), splitItems(tab)));
    }
    if (node && !page) {
      items.push(...oneNetworkItem(node));
      const management = pageItem(node);
      if (management?.likely) items.push(management.item);
      if (withDocker.has(node.id)) items.push(...dockerItem(tab.target, node.name, node));
    }
    // The page of a vCenter is in front: its machines are one step away.
    if (node && tab.protocol === "web") items.push(...importItem(node));
    if (onNetwork(tab.protocol)) {
      // The page of a host has an address of its own, for the port test only.
      if (page) items.push({ label: t("menu.port_test"), disabled: !host, run: () => host && openPortTest(tab.title, host, null, tab.protocol, node?.id ?? null) });
      else items.push(toolItem({ target: tab.target, title: tab.title, host, port: port ?? null, protocol: tab.protocol, node }));
    } else if (tab.protocol === "serial") items.push(logsItem(host, node?.name));
    if (node) items.push(colorItem(node));
    items.push(
      "separator",
      { label: t("tabmenu.close"), hint: tab.key === activeTab ? "Ctrl+Shift+W" : undefined, run: () => closeTab(tab.key) },
      submenu(t("tabmenu.close_more"), [
        { label: t("tabmenu.close_others"), disabled: keys.length < 2, run: () => void closeTabs(keys.filter((k) => k !== tab.key), tab.key) },
        { label: t("tabmenu.close_right"), disabled: at === keys.length - 1, run: () => void closeTabs(keys.slice(at + 1), tab.key) },
        { label: t("tabmenu.close_left"), disabled: at <= 0, run: () => void closeTabs(keys.slice(0, at), tab.key) },
      ]),
    );
    return items;
  }

  const sendCommand = (text: string, run: boolean) => {
    if (activeTerminal?.windowed) return sendToWindow(activeTerminal.key, text, run);
    return (commandTarget && terminals.current.get(commandTarget.key)?.send(text, run)) ?? "closed";
  };

  const copyText = (text: string) =>
    navigator.clipboard
      .writeText(text)
      .then(() => setNotice(t("app.copied", { text })))
      .catch((err) => setError(errorText(err)));

  /** Menu of an address selected in the terminal. */
  function addressItems(address: Address): (MenuItem | "separator")[] {
    const copy = (text: string): MenuItem => ({ label: text, hint: t("common.copy"), run: () => void copyText(text) });
    /** Port of the switch it is plugged in at. */
    const where = (query: string): MenuItem[] => (hasNetwork ? [{ label: t("where.menu"), advanced: true, run: () => setNetWhere({ query, near: nodeOfActive }) }] : []);
    if (address.kind === "mac") return [...macForms(address.mac).map(copy), ...(hasNetwork ? ["separator" as const] : []), ...where(macForms(address.mac)[0]!)];
    const { ip, port, network } = address;
    const items: (MenuItem | "separator")[] = hostsAt(tree.nodes, ip)
      .slice(0, 5)
      .map((node) => ({ label: t("ip.connect", { name: node.name }), hint: protocolTag(node.protocol), run: () => void openNode(node) }));
    if (items.length > 0) items.push("separator");
    items.push(copy(ip), { label: t("port.title"), run: () => setPortTest({ title: ip, host: ip, port, near: nodeOfActive }) }, { label: t("calc.title"), advanced: true, run: () => setCalc(network ?? `${ip}${ip.includes(":") ? "/64" : "/24"}`) }, ...where(ip));
    return items;
  }

  /** Rows of the palette for a network or a MAC address that was typed. */
  const typedItems = useCallback((query: string): PaletteItem[] => {
    const group = t("calc.group");
    const net = calcNetwork(query);
    if (net) return calcRows(net).map(({ key, value }) => ({ id: `calc-${key}`, group, label: value, hint: t(`calc.${key}`), run: () => void copyText(value) }));
    const typed = readAddress(query);
    return typed?.kind === "mac" ? macForms(typed.mac).map((form) => ({ id: `mac-${form}`, group: "MAC", label: form, hint: t("common.copy"), run: () => void copyText(form) })) : [];
    // copyText only touches setters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const firstTab = (list: Tab[]) => list.find((tb) => tb.key === activeTab) ?? list[0];
  const pasteTab = firstTab(tabs.filter((tb) => tb.paste && tb.paste.phase !== "done"));
  /** A running countdown before one that has ended, the shortest first. */
  const rollbackTab = tabs
    .filter((tb) => tb.watch.rollback)
    .sort((a, b) => {
      const rank = (tb: Tab) => (["running", "sent"].includes(tb.watch.rollback!.state) ? 0 : 1);
      return rank(a) - rank(b) || a.watch.rollback!.until - b.watch.rollback!.until;
    })[0];
  const rollbackShown = tabs.find((tb) => tb.key === rollbackOf && tb.watch.rollback);

  /** Only what the window has shown, and only at a prompt of the device it is for. */
  function sendForRollback(tab: Tab, command: string) {
    const handle = terminals.current.get(tab.key);
    const { rollback } = tab.watch;
    if (!handle || !rollback) return setNotice(t("rollback.no_session"));
    if (!maySend(rollback, handle, command)) return;
    const result = handle.send(command, true);
    if (result === "sent") setRollbackOf(null);
    else setNotice(t(result === "busy" ? "paste.busy" : result === "pager" ? "command.pager" : "rollback.no_session"));
  }

  /** The command vault: beside the terminal, without one in the sidebar. */
  function showCommands(id?: string) {
    if (activeTerminal) {
      setCommandsOpen(true);
      setPortsOpen(false);
    } else showVaultInTools(true);
    if (id) setCommandPick({ id });
  }

  /** The import / export dialog; with a folder, on its export. */
  function openImport(folder: string | null, toExport = folder !== null) {
    setExportFolder(folder);
    setExportFirst(toExport);
    setOverlay("import");
  }

  /** Hosts of a team list are among the selected rows: they cannot be changed together. */
  const pickedTeam = pickedIds.some((id) => nodesById.get(id)?.team);
  /** The password of a shared login is only for the administrators of the list to see. */
  const mayShowPassword = (node: TreeNode) => !node.sharedLogin || teamRight(node) === "edit";
  const teamRight = (node: TreeNode) => rightIn(team?.lists.find((list) => list.id === node.team));

  /** Change a team list; what comes back is the state after it. */
  function runTeam(work: () => Promise<TeamState>) {
    setNotice(t("team.saving"));
    work()
      .then((next) => {
        setTeam(next);
        setNotice(null);
      })
      .catch((err) => {
        setNotice(null);
        setError(errorText(err));
        // Somebody else was faster: show what there is now.
        void api.teamState().then(setTeam).catch(() => undefined);
      });
  }

  /** Folders of a list a node can be put into; the list itself is the top. */
  function teamFolders(list: string, target: EditorTarget): FolderOption[] {
    const skip = new Set(target.mode === "edit" ? [target.id] : []);
    return folderChoices({ roots: [list], nodes: tree.nodes }, skip);
  }

  function editTeamNode(node: TreeNode) {
    const right = teamRight(node);
    if (node.team && node.team !== node.id && right) setTeamEditor({ list: node.team, target: { mode: "edit", id: node.id }, propose: right === "propose" });
    else setNotice(t("team.no_edit"));
  }

  /** Changing, adding and deleting in a team list, or proposing that. */
  function teamItems(node: TreeNode): (MenuItem | "separator")[] {
    const list = node.team!;
    const right = teamRight(node);
    if (!right) return [];
    const propose = right === "propose";
    const top = node.id === list;
    const items: (MenuItem | "separator")[] = ["separator"];
    if (!top) items.push({ label: t(propose ? "team.propose_edit" : "team.edit"), hint: "F2", run: () => editTeamNode(node) });
    const parent = node.isFolder ? node.id : node.parent;
    const add = (isFolder: boolean) => () => setTeamEditor({ list, target: { mode: "create", parent, isFolder }, propose });
    items.push({ label: t(propose ? "team.propose_host" : "palette.new_conn"), run: add(false) });
    if (!propose) items.push({ label: t("palette.new_folder"), run: add(true) });
    if (!top) items.push({ label: t(propose ? "team.propose_delete" : "menu.delete"), danger: true, run: () => setTeamDelete({ list, ids: [node.id], propose }) });
    return items;
  }

  /** The selection is within one list this person may change. */
  function pickedTeamItems(): MenuItem[] {
    const first = nodesById.get(pickedIds[0] ?? "");
    const list = first?.team;
    const right = first && teamRight(first);
    if (!list || !right || pickedIds.some((id) => id === list || nodesById.get(id)?.team !== list)) return [];
    const propose = right === "propose";
    return [{ label: t(propose ? "team.propose_delete" : "menu.delete"), danger: true, run: () => setTeamDelete({ list, ids: pickedIds, propose }) }];
  }

  /** Copy a personal folder or host into a list this person manages. */
  function copyToTeam(node: TreeNode): (MenuItem | "separator")[] {
    const lists = team?.lists.filter((list) => list.isAdmin) ?? [];
    if (lists.length === 0) return [];
    const copy = (id: string) => () => runTeam(() => api.teamCopyIn(id, null, [node.id]));
    return [{ label: t("team.copy_in"), run: () => undefined, submenu: lists.map((list) => ({ label: list.name, run: copy(list.id) })) }];
  }

  function menuItems(node: TreeNode): (MenuItem | "separator")[] {
    if (picked.has(node.id)) {
      return [
        { label: t("bulk.edit"), hint: "F2", disabled: pickedTeam, run: () => setBulkOpen(true) },
        { label: t("run.menu"), advanced: true, disabled: !hostsOf(tree, picked).some(canRun), run: () => setBulkCommand({ ids: pickedIds }) },
        ...networkItem(pickedIds, hostsOf(tree, picked)),
        watchItem(hostsOf(tree, picked)),
        ...pickedTeamItems(),
        { label: t("bulk.clear"), hint: "Esc", run: clearPicked },
      ];
    }
    const items = node.isFolder ? folderItems(node) : hostItems(node);
    if (node.team) items.push(...teamItems(node));
    else items.push("separator", { label: t("menu.delete"), danger: true, run: () => void removeNode(node) });
    return items;
  }

  /** What is seldom needed about the entry itself: name, colour, tags, device type, place. */
  function moreItem(node: TreeNode): MenuItem {
    const place: MenuItem[] = node.isFolder
      ? []
      : [
          { label: node.isFavorite ? t("tree.unfavorite") : t("tree.favorite"), run: () => toggleFavorite(node) },
          { label: t("palette.reveal"), run: () => revealInTree(node.id) },
        ];
    if (node.team) return submenu(t("menu.more_team"), [colorItem(node), ...place]);
    return submenu(t("menu.more"), [
      { label: t("menu.rename"), run: () => setRenaming(node.id) },
      // Cloning a host is an everyday step and stands in the menu itself.
      ...(node.isFolder ? [cloneItem(node)] : []),
      "separator",
      colorItem(node),
      tagItem(node),
      ...(node.isFolder || SSH_PROTOCOLS.includes(node.protocol) ? [{ label: t("kind.menu"), advanced: true, run: () => setKindFor(node.id) }] : []),
      ...(place.length > 0 ? ["separator" as const, ...place] : []),
      ...copyToTeam(node),
    ]);
  }

  const cloneItem = (node: TreeNode): MenuItem => ({ label: t("menu.clone"), hint: "Ctrl+D", run: () => void duplicateNode(node.id) });

  function hostItems(node: TreeNode): (MenuItem | "separator")[] {
    const { protocol, host } = node;
    const items: (MenuItem | "separator")[] = [{ label: t("menu.connect"), run: () => void openNode(node) }];
    if (protocol === "ssh" || protocol === "sftp") items.push({ label: t("menu.open_sftp"), run: () => void openNode(node, { sftp: true }) });
    if (protocol === "ssh") {
      const beside = (label: string, direction: SplitDirection): MenuItem => ({ label, run: () => active && void openBeside(node, active, direction) });
      const another: MenuItem = { label: t("menu.open_another"), run: () => void openNode(node, { another: true }) };
      items.push(active && canSplit(active) ? submenu(t("menu.open_other"), [another, beside(t("split.beside_row"), "row"), beside(t("split.beside_column"), "column")]) : another);
    }
    if (protocol === "rdp") {
      items.push(
        submenu(t("menu.rdp_modes"), [
          { label: t("menu.rdp_embedded"), run: () => void openRdpWith(node, "embedded") },
          ...(nativeRdp ? [{ label: t("menu.rdp_native"), run: () => void openRdpWith(node, "embedded_native") }] : []),
          ...(node.sharedLogin || !nativeRdp ? [] : [{ label: t("menu.rdp_mstsc"), run: () => void openRdpWith(node, "external_mstsc") }]),
        ]),
      );
    }
    if (onNetwork(protocol)) items.push(watchItem([node]));
    items.push("separator", ...oneNetworkItem(node), ...shareItems({ kind: "node", id: node.id }, node.name, host, protocol));
    const page = pageItem(node);
    if (page?.likely) items.push(page.item);
    if (withDocker.has(node.id)) items.push(...dockerItem({ kind: "node", id: node.id }, node.name, node));
    if (protocol === "web") items.push(...importItem(node));
    if (onNetwork(protocol)) items.push(toolItem({ target: { kind: "node", id: node.id }, title: node.name, host, port: node.port, protocol, node }));
    else if (protocol === "serial") items.push(logsItem(host, node.name));
    items.push("separator");
    // The domain list may have one for an RDP host.
    const mayHavePassword = node.hasCredential || protocol === "rdp" || !!node.team;
    if (mayShowPassword(node)) items.push({ label: t("menu.password"), disabled: !mayHavePassword || !status?.unlocked, run: () => void showPassword(node) });
    items.push({ label: t("menu.copy_host"), disabled: !host, run: () => copyHost(node) }, "separator");
    if (!node.team) items.push(cloneItem(node), { label: t("menu.edit"), hint: "F2", run: () => setEditor({ mode: "edit", id: node.id }) });
    items.push(moreItem(node));
    return items;
  }

  function folderItems(node: TreeNode): (MenuItem | "separator")[] {
    const inside = connectionsIn(node);
    const none = inside.length === 0;
    const items: (MenuItem | "separator")[] = [
      { label: t("menu.open_all"), disabled: none, run: () => void openAll(inside, node.name) },
      { label: t("run.menu"), advanced: true, disabled: !inside.some(canRun), run: () => setBulkCommand({ ids: [node.id] }) },
      checkItem(inside, node.name),
      watchItem(inside),
      ...networkItem([node.id], inside),
      "separator",
    ];
    if (node.team) {
      items.push(colorItem(node));
      if (!node.parent) items.push("separator", { label: t("team.manage"), run: () => setTeamOpen({ start: null, manage: node.id }) }, { label: t("team.menu"), run: () => setTeamOpen({ start: null }) });
      return items;
    }
    items.push(
      { label: t("menu.edit"), hint: "F2", run: () => setEditor({ mode: "edit", id: node.id }) },
      moreItem(node),
      "separator",
      { label: t("menu.export"), disabled: none, run: () => openImport(node.id) },
      ...(offerTeam ? [{ label: t("team.from_folder"), disabled: none, run: () => setTeamOpen({ start: node.id }) }] : []),
    );
    return items;
  }

  /** Tabs, splits, tunnels and the file editor stay as they are unless `closing`; windows with data of the vault close in both cases. */
  function lock() {
    const closing = settingsRef.current.security.lock_closes_sessions;
    restoredRef.current = false;
    layoutRun.current++;
    keptRef.current = !closing;
    setKept(!closing);
    if (closing) {
      endSessions();
      setTeam(null);
    }
    setOverlay(null);
    setReveal(null);
    setTeamUnread(false);
    setTeamOpen(null);
    setTeamEditor(null);
    setTeamDelete(null);
    setBulkOpen(false);
    setBulkCommand(null);
    setConfigBackup(null);
    setDeviceRead(null);
    setNetWhere(null);
    setKindFor(null);
    setPortsOf(null);
    forgetNet();
    setFirewallQuery(null);
    setPacketCapture(null);
    dropCapture();
    setSessionLogs(null);
    dropHeld();
    setBulkDone(null);
    setJustDeleted(null);
    setPortTest(null);
    setShareName(null);
    setShareLogin(null);
    setPopover(null);
    setTabMenu(null);
    setSmartMenu(null);
    setSmartEdit(null);
    setWorkspaceEdit(null);
    setTagsOf(null);
    setToolsOpen(false);
    setNetTool(null);
    forgetTemplateTable();
    // Nobody watches the open port any more; a file on its way still arrives.
    closeFileServer(false);
    setPageOf(null);
    setImportAt(null);
    setDuplicates(false);
    setDeletedOpen(false);
    setDocker(null);
    setLinuxServices(null);
    setWindowsServer(null);
    void api.probeStop();
    api.vaultLock(!closing).then(setStatus).catch((err) => {
      // Still open.
      setKept(false);
      restoredRef.current = true;
      setError(errorText(err));
    });
  }

  function endSessions() {
    // Unsaved edits come back after unlocking; their session is closed by then.
    const draft = editedDraft.current?.() ?? null;
    setEdited((now) => (now && draft ? { ...now, draft } : null));
    setTabs([]);
    setSplits([]);
    forgetTunnels();
  }

  // Native tab content (embedded web pages, the Windows RDP control) is drawn above the page,
  // so it is hidden while any dialog, menu or list of the page may reach over the tab area.
  // On Windows (`nativeRdp`) both stay visible under a menu or the command palette: they leave its area free.
  const menuOpen = !!(menu || tabMenu || smartMenu || popover || overlay === "palette");
  const kindNode = kindFor ? nodesById.get(kindFor) : undefined;
  const dialogOpen = !!(locked || newKeys || jumpQuestion || betaNotice || kindNode || edited || (overlay && overlay !== "palette") || teamOpen || teamEditor || teamDelete || updateOpen || editor || bulkOpen || bulkCommand || configBackup || firewallQuery || packetCapture || deviceRead || netWhere || portsOf || sessionLogs || smartEdit || workspaceEdit || tagsOf || toolsOpen || netTool || pageOf || importAt !== null || ipScan !== null || duplicates || deletedOpen || linuxServices || windowsServer || portTest || shareName || shareLogin || reveal || dragging);
  // The result list of the host search stays inside the sidebar, so it hides no tab; it only keeps the keyboard.
  const covered = menuOpen || dialogOpen || searchOpen;

  const activeSplit = splitOf(splits, activeTab);
  // Two terminals in view: the keyboard follows the active tab, never the one beside it.
  // The menus and buttons that arrange the panes give it back too.
  const layout = activeSplit ? `${activeSplit.first} ${activeSplit.second} ${activeSplit.direction}` : "";
  const lastLayout = useRef(layout);
  useEffect(() => {
    const before = lastLayout.current;
    lastLayout.current = layout;
    if ((!layout && !before) || !activeTab || covered) return;
    const focused = document.activeElement;
    const pane = focused?.closest<HTMLElement>("[data-pane]");
    // Text fields elsewhere (search, properties, command vault) keep it.
    if (pane ? pane.dataset.pane === activeTab : focused?.matches("input, textarea, select, [contenteditable='true']")) return;
    focusPane(activeTab);
    // Not when a dialog closes: it gives the keyboard back by itself.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab, layout]);

  // Global shortcuts: Ctrl+K palette, Ctrl+Shift+Q quick connect, F2 edit, Ctrl+Shift+W close tab, Ctrl+Shift+S SFTP panel, Ctrl+Shift+E other terminal.
  useEffect(() => {
    if (!status?.unlocked) return;
    const onKey = (e: KeyboardEvent) => {
      // The file editor has unsaved text and its own keys.
      if (edited) return;
      // The file lists of the SFTP panel have keys of their own (F2).
      if ((e.key === "F2" || e.key.toLowerCase() === "d") && document.activeElement?.closest("[data-files]")) return;
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        if (activeTerminal) toggleAside("commands");
        else showVaultInTools(true);
      } else if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOverlay((o) => (o === "palette" ? null : "palette"));
      } else if (mod && e.shiftKey && e.key.toLowerCase() === "q") {
        e.preventDefault();
        setOverlay("quick");
      } else if (mod && !e.shiftKey && e.key.toLowerCase() === "d" && selected && picked.size === 0 && !bulkOpen && !bulkCommand && !configBackup && !firewallQuery && !packetCapture && !netTool && !deviceRead && !netWhere && !portsOf && !sessionLogs && !editor && !overlay && !teamOpen && !teamEditor && !teamDelete && !renaming && !isTyping()) {
        e.preventDefault();
        if (!nodesById.get(selected)?.team) void duplicateNode(selected);
      } else if (mod && e.key === ",") {
        e.preventDefault();
        setOverlay((o) => (o === "settings" ? null : "settings"));
      } else if (e.key === "F2" && selected && !editor && !bulkOpen && !bulkCommand && !configBackup && !firewallQuery && !packetCapture && !netTool && !deviceRead && !netWhere && !portsOf && !sessionLogs && !teamOpen && !teamEditor && !teamDelete) {
        e.preventDefault();
        const node = nodesById.get(selected);
        if (picked.size > 0 && pickedTeam) setNotice(t("team.no_edit"));
        else if (picked.size === 0 && node?.team) editTeamNode(node);
        else if (picked.size > 0) setBulkOpen(true);
        else setEditor({ mode: "edit", id: selected });
      } else if (mod && e.shiftKey && e.key.toLowerCase() === "w" && activeTab) {
        e.preventDefault();
        closeTab(activeTab);
      } else if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "s" && active && TERMINAL_PROTOCOLS.includes(active.protocol)) {
        // Kept from the terminal in every case: as Ctrl+S it would freeze the remote screen (XOFF).
        e.preventDefault();
        e.stopPropagation();
        if (!e.repeat && !covered && hasSftp(active)) toggleSftp(active);
      } else if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "e" && activeSplit) {
        e.preventDefault();
        e.stopPropagation();
        if (!e.repeat && !covered) setActiveTab(partnerOf(splits, activeTab));
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [status?.unlocked, selected, picked, bulkOpen, bulkCommand, configBackup, firewallQuery, packetCapture, netTool, deviceRead, netWhere, portsOf, sessionLogs, editor, activeTab, overlay, teamOpen, teamEditor, teamDelete, team, pickedTeam, nodesById, renaming, duplicateNode, !!activeTerminal, active, covered, edited, splits]);

  /** Rows for a command on several hosts: the selection, or the one folder that is selected. */
  const chosenIds = picked.size > 0 ? pickedIds : selectedNode?.isFolder ? [selectedNode.id] : [];
  /** Switch or firewall in front or selected: the likely receiver of a file. */
  const deviceAddress = (active?.protocol === "ssh" && (active.target.kind === "node" ? nodesById.get(active.target.id)?.host : active.target.host)) || (selectedNode?.protocol === "ssh" && selectedNode.host) || undefined;
  const hasTunnels = !!tunnels.saved?.length;
  const netTools: NetTool[] = [
    // With hosts chosen in the tree their monitoring starts at once.
    { id: "monitor", run: () => (chosenIds.length === 0 || monitorNow() ? setNetTool({ kind: "monitor" }) : watchItem(hostsOf(tree, chosenIds)).run()) },
    { id: "scan", run: () => openIpScan() },
    { id: "trace", run: () => setNetTool({ kind: "trace" }) },
    { id: "template", run: () => setNetTool({ kind: "template" }) },
    { id: "tftp", run: () => setNetTool({ kind: "tftp", device: deviceAddress }) },
    { id: "tunnel", run: () => setNetTool({ kind: "tunnel" }) },
    ...(smbShares ? [{ id: "smb" as const, run: () => setNetTool({ kind: "smb" }) }] : []),
  ];
  const chosenFirewall = selectedNode && picked.size === 0 && canRun(selectedNode) ? selectedNode.id : null;
  const paletteItems: PaletteItem[] = (() => {
    const items: PaletteItem[] = [];
    for (const node of tree.nodes) {
      if (node.isFolder) continue;
      items.push({
        id: `n-${node.id}`,
        group: protocolTag(node.protocol),
        label: node.name,
        hint: node.host ?? undefined,
        description: node.description,
        nodeId: node.id,
        run: () => void openNode(node),
        reveal: () => revealInTree(node.id),
      });
    }
    // Opens the command with its preview, nothing runs from here.
    for (const c of library.commands) {
      items.push({ id: `c-${c.id}`, group: c.group || t("palette.group_vault"), label: c.name, hint: c.command, run: () => showCommands(c.id) });
    }
    for (const w of workspaces) {
      items.push({ id: `w-${w.id}`, group: t("workspace.one"), label: w.name, hint: t("workspace.tabs", { n: w.layout.tabs.length }), run: () => void openWorkspace(w) });
    }
    // Of the open tab, else of the chosen host.
    const openHost = active?.target.kind === "node" ? nodesById.get(active.target.id) : undefined;
    const dockerNode = openHost ?? (active ? undefined : selectedNode);
    const dockerRow = active && !openHost ? dockerItem(active.target, active.title) : dockerNode ? dockerItem({ kind: "node", id: dockerNode.id }, dockerNode.name, dockerNode) : [];
    const linuxRow = active && !openHost ? linuxItem(active.target, active.title) : dockerNode ? linuxItem({ kind: "node", id: dockerNode.id }, dockerNode.name, dockerNode) : [];
    const linuxTitle = t("linsrv.action", { host: dockerNode?.name ?? active?.title ?? "" });
    const windowsRow = active && !openHost ? windowsItem(active.target, active.title) : dockerNode ? windowsItem({ kind: "node", id: dockerNode.id }, dockerNode.name, dockerNode) : [];
    const windowsTitle = t("winsrv.action", { host: dockerNode?.name ?? active?.title ?? "" });
    const dockerTitle = t("docker.title", { host: dockerNode?.name ?? active?.title ?? "" });
    const actions: [string, string, () => void][] = [
      ["quick", t("palette.quick"), () => setOverlay("quick")],
      ["new-conn", t("palette.new_conn"), () => setEditor({ mode: "create", parent: targetFolder, isFolder: false })],
      ["new-folder", t("palette.new_folder"), () => setEditor({ mode: "create", parent: targetFolder, isFolder: true })],
      ["new-smart", t("smart.new"), () => setSmartEdit({ folder: null })],
      ...(layoutNow.tabs.length > 0 ? [["save-workspace", t("workspace.save_open"), () => setWorkspaceEdit({ workspace: null })] as [string, string, () => void]] : []),
      ["calc", t("calc.title"), () => setCalc("")],
      ["generator", t("generator.title"), () => setGenerator(true)],
      ["commands", t("palette.commands"), () => showCommands()],
      ["run", t("run.title"), () => setBulkCommand({ ids: chosenIds })],
      ["config", t("config.title"), () => setConfigBackup({ ids: [] })],
      ["config-search", t("config.search_all"), () => setConfigBackup({ ids: [], tab: "search" })],
      ["config-audit", t("config.audit_all"), () => setConfigBackup({ ids: [], tab: "audit" })],
      ["config-daily", t("daily.title"), () => setConfigBackup({ ids: [] })],
      ["check", t("check.title"), () => setDeviceRead({ show: "check", ids: [] })],
      ["inventory", t("inv.title"), () => setDeviceRead({ show: "inventory", ids: [] })],
      ["where", t("where.title"), () => setNetWhere({})],
      ["firewall-query", t("fw.title"), () => setFirewallQuery({ id: chosenFirewall })],
      ["packet-capture", t("cap.title"), () => setPacketCapture({ id: chosenFirewall })],
      ...dockerRow.map(({ run }): [string, string, () => void] => ["docker", dockerTitle, run]),
      ...linuxRow.map(({ run }): [string, string, () => void] => ["linsrv", linuxTitle, run]),
      ...windowsRow.map(({ run }): [string, string, () => void] => ["winsrv", windowsTitle, run]),
      ["logs", t("logs.title"), () => setSessionLogs({ owner: null })],
      ["tools", t("tools.title"), () => setToolsOpen(true)],
      ["duplicates", t("dup.title"), () => setDuplicates(true)],
      ["deleted", t("deleted.title"), () => setDeletedOpen(true)],
      ...netTools.map(({ id, run }): [string, string, () => void] => [`net-${id}`, t(`nettools.${id}`), run]),
      ["import", t("palette.import"), () => openImport(null)],
      ["virtual", t("virtual.title"), openVirtualImport],
      ["team", t("team.title"), () => setTeamOpen({ start: null })],
      ["settings", t("palette.settings"), () => setOverlay("settings")],
      ["mode", t(advanced ? "mode.to_basic" : "mode.to_advanced"), () => void saveGeneral({ advanced: !advanced })],
      ["lock", t("palette.lock"), lock],
    ];
    for (const [id, label, fn] of actions) items.push({ id: `a-${id}`, group: t("palette.group_command"), label, advanced: !advanced && ADVANCED_ACTIONS.has(id), typedOnly: id === "team" && !offerTeam, run: fn });
    return items;
  })();

  /** With the system and address of the chosen host, when it is one that can be read. */
  function openVirtualImport() {
    setImportAt(importStart(selectedNode) ?? { source: "proxmox", address: "" });
  }
  /** With the subnet of the chosen host, unless another one was typed. */
  function openIpScan(start?: ScanStart) {
    setPortTest(null);
    setIpScan(start ?? { range: subnetOf(selectedNode?.host) });
  }
  const newConnection = () => setEditor({ mode: "create", parent: targetFolder, isFolder: false });
  const newFolder = () => setEditor({ mode: "create", parent: targetFolder, isFolder: true });
  const popoverItems = (kind: Exclude<Popover["kind"], "theme">): (MenuItem | "separator")[] => {
    const create: MenuItem[] = [
      { label: t("palette.new_conn"), run: newConnection },
      { label: t("palette.new_folder"), run: newFolder },
      { label: t("smart.new"), advanced: smart.views.length === 0, run: () => setSmartEdit({ folder: null }) },
    ];
    switch (kind) {
      case "new":
        return [...create, "separator", { label: t("scan.menu"), run: () => openIpScan() }, { label: t("virtual.menu"), run: openVirtualImport }];
      case "main":
        return [
          submenu(t("menu.new"), create),
          submenu(t("workspace.menu"), workspaceItems()),
          submenu(t("menu.import_export"), [
            { label: t("menu.files"), run: () => openImport(null) },
            { label: t("scan.menu"), run: () => openIpScan() },
            { label: t("virtual.menu"), run: openVirtualImport },
          ]),
          "separator",
          ...(hasNetwork ? [{ ...submenu(t("net.menu"), networkItems([])), advanced: true }] : []),
          submenu(t("menu.tools"), [
            { label: t("logs.menu"), run: () => setSessionLogs({ owner: null }) },
            { label: t("dup.menu"), run: () => setDuplicates(true) },
            { label: t("tools.menu"), advanced: tools.length === 0, run: () => setToolsOpen(true) },
          ]),
          { label: t("deleted.menu"), run: () => setDeletedOpen(true) },
          ...(offerTeam ? [{ label: t("team.menu"), run: () => setTeamOpen({ start: null }) }] : []),
          "separator",
          { label: t("mode.menu"), checked: advanced, run: () => void saveGeneral({ advanced: !advanced }) },
          { label: t("shortcut.settings"), hint: "Ctrl+,", run: () => setOverlay("settings") },
          { label: t("palette.lock"), run: lock },
        ];
      case "workspaces":
        return workspaceItems();
      case "network":
        return networkItems(pickedIds);
      case "split":
        if (!active) return [];
        if (!canSplit(active)) return windowItems(active);
        // A serial port has no window of its own.
        return active.protocol === "ssh" ? [...splitItems(active), "separator", ...windowItems(active)] : splitItems(active);
      case "tabs":
        return tabGroups.flatMap((g) =>
          g.tabs.map((tb) => ({ label: tb.title, hint: g.label || undefined, checked: tb.key === activeTab, run: () => focusTab(tb.key), remove: { label: t("tabs.close_named", { name: tb.title }), run: () => closeTab(tb.key) } })),
        );
    }
  };

  if (!status) {
    return <div className="flex h-full items-center justify-center text-slate-500">{error ?? t("app.loading")}</div>;
  }
  const lockScreen = !status.unlocked && (
    <UnlockScreen
      status={status}
      justStarted={settingsLoaded && justStarted.current}
      lockedAgain={!justStarted.current}
      keepSessions={kept}
      language={language}
      onLanguage={saveLanguage}
      onStatus={setStatus}
      onUnlocked={async (st) => {
        changedRef.current = !!status.changes;
        if (kept && !st.initialized) {
          // The vault was reset, which closed the sessions. This page stays below, so that the screen keeps its message.
          endSessions();
          setEdited(null);
          setEditor(null);
          setTeam(null);
        }
        if (!status.initialized && st.initialized && !st.passwordless) {
          const stored = settingsRef.current;
          await api
            .updateSettings({ ...stored, security: { ...stored.security, auto_lock_minutes: NEW_VAULT_AUTO_LOCK } })
            .then(setSettings)
            .catch((err) => setError(errorText(err)));
        }
        setStatus(st);
        if (st.hello === "broken") setNotice(t("hello.turn_on_again"));
        // Opened with the recovery key, which is used up now.
        if (status.recovery && !st.recovery && st.initialized) setNotice(t("unlock.recovery_used"));
      }}
    />
  );
  if (lockScreen && !kept) return lockScreen;

  /** Width the command vault or the ports take from every terminal. */
  const vaultWidth = commandsOpen || portsShown ? commandsWidth : 0;
  const menuTab = tabMenu ? tabs.find((tb) => tb.key === tabMenu.key) : undefined;
  const pill = (view: "servers" | "tools", icon: "servers" | "bolt", label: string) => (
    <button
      type="button"
      title={label}
      aria-label={label}
      aria-pressed={sidebarView === view}
      onClick={() => (view === "tools" ? showToolList() : setSidebarView(view))}
      className={`flex h-6 w-7 items-center justify-center rounded-full ${
        sidebarView === view ? "bg-slate-700 text-slate-100 shadow-sm" : "text-slate-400 hover:text-slate-200"
      }`}
    >
      <ChromeIcon name={icon} size={14} />
    </button>
  );
  const heading = fresh ? "text-[13px] font-semibold text-slate-200" : "text-xs font-semibold uppercase tracking-wide text-slate-200";
  // Six icons and the view switch need 240px; below that, back/forward sit next to the tabs.
  const narrowSidebar = sidebarWidth < 244;
  const historyButtons = (
    <>
      <IconButton icon="left" label={t("app.back")} disabled={activeTab ? history.pos <= 0 : history.pos < 0} onClick={() => visit(-1)} />
      <IconButton icon="right" label={t("app.forward")} disabled={!activeTab || history.pos >= history.stack.length - 1} onClick={() => visit(1)} />
    </>
  );
  return (
    <>
    <div className="flex h-full flex-col" data-app inert={locked} style={locked ? { visibility: "hidden" } : undefined}>
      <div className="app-frame flex min-h-0 flex-1">
      {cabin && (
        <Rail
          places={[
            { id: "servers", icon: "servers", open: sidebarOpen && sidebarView === "servers", run: () => showSidebar("servers") },
            { id: "tools", icon: "bolt", open: sidebarOpen && sidebarView === "tools" && !vaultInTools, run: () => (vaultInTools ? showToolList() : showSidebar("tools")) },
            { id: "commands", icon: "commands", open: activeTerminal ? commandsOpen : vaultShown, run: () => (activeTerminal ? setCommandsOpen((o) => !o) : toggleVaultInTools()) },
            { id: "logs", icon: "log", run: () => setSessionLogs({ owner: null }) },
            ...(offerTeam ? [{ id: "team" as const, icon: "team" as const, run: () => setTeamOpen({ start: null }) }] : []),
          ]}
          actions={[
            { id: "settings", icon: "sliders", run: () => setOverlay("settings") },
            { id: "lock", icon: "lock", run: lock },
          ]}
        />
      )}
      <aside className={`shrink-0 flex-col bg-slate-900 ${sidebarOpen ? "flex" : "hidden"}`} style={{ width: sidebarWidth }}>
        <div className="flex h-10 shrink-0 items-center border-b border-slate-800 px-1.5">
          <IconButton icon="menu" label={t("app.menu")} open={popover?.kind === "main"} onClick={(e) => togglePopover("main", e.currentTarget)} />
          <IconButton icon="sidebar" label={t("app.sidebar_hide")} onClick={() => setSidebarOpen(false)} />
          <IconButton icon="plus" label={t("app.new_more")} open={popover?.kind === "new"} onClick={(e) => togglePopover("new", e.currentTarget)} />
          <IconButton icon="search" label={`${t("app.find")} (Ctrl+K)`} onClick={() => setOverlay("palette")} />
          {!narrowSidebar && historyButtons}
          {!cabin && (
            <div role="group" aria-label={t("app.sidebar_view")} className="ml-auto flex shrink-0 items-center rounded-full bg-slate-800 p-0.5">
              {pill("servers", "servers", t("app.view_servers"))}
              {pill("tools", "bolt", t("app.view_tools"))}
            </div>
          )}
        </div>
        {sidebarView === "tools" && (
          <ToolsPanel
            broadcast={broadcast}
            broadcastTabs={broadcastTabs.map((tb) => ({ key: tb.key, title: tb.title, address: addressOf(tb), on: isPicked(picks, tb.key) }))}
            onPick={(key) => setPicks((prev) => togglePick(prev, key, sshKeys))}
            onPickAll={(on) => {
              const listed = broadcastTabs.map((tb) => tb.key);
              setPicks((prev) => (on ? pickAll(prev, listed) : pickNone(prev, listed, sshKeys)));
            }}
            onBroadcast={(patch) => setBroadcast((b) => ({ ...b, ...patch }))}
            onSend={sendBroadcast}
            onConnect={(target, title) => void openTarget(target, title, target.protocol)}
            library={library}
            onLibrary={setLibrary}
            commandTarget={commandTarget}
            commandNear={commandNear}
            vaultOpen={vaultInTools}
            onVault={showVaultInTools}
            commandPick={commandPick}
            onCommand={sendCommand}
            onFirewall={askFirewall}
            onScan={openIpScan}
            onMany={(command) => setBulkCommand({ ids: chosenIds, command })}
            packChoices={settings.commands.packs}
            onPackChoices={changePacks}
            netTools={advanced ? netTools : netTools.filter(({ id }) => id === "monitor" || (id === "tunnel" && hasTunnels))}
          />
        )}
        {/* Kept mounted so the tree's scroll position and unsaved panel edits survive a view switch. */}
        <div className={`min-h-0 flex-1 flex-col ${sidebarView === "servers" ? "flex" : "hidden"}`}>
        <div className={`flex h-7 shrink-0 items-center pl-3.5 pr-1.5 ${heading}`}>
          <span className="truncate">{t("app.connections")}</span>
          <span className="ml-1.5 mr-auto rounded-full bg-slate-800 px-1.5 text-[10px] font-normal leading-4 tabular-nums text-slate-300" title={t("tree.host_count", { n: hostTotal })}>
            {hostTotal}
          </span>
          <span className="flex origin-right scale-[0.8]">
            <IconButton icon="refresh" label={t("tree.refresh_status")} onClick={refreshStatus} />
            <IconButton icon={anyExpanded ? "collapse" : "expand"} label={anyExpanded ? t("tree.collapse_all") : t("tree.expand_all")} onClick={toggleAllFolders} />
          </span>
        </div>
        <TreeView
          tree={tree}
          selected={selected}
          picked={picked}
          renaming={renaming}
          hostStatus={hostStatus}
          counts={folderCounts}
          health={health}
          onRows={showRows}
          onSelect={selectNode}
          onPick={(id, how) => setSelection((now) => pick(tree, now, id, how))}
          onOpen={(node) => void openNode(node)}
          onMove={moveNodes}
          onToggle={toggleFolder}
          onContextMenu={(node, x, y) => setMenu({ node, x, y })}
          onRename={(id, name) => {
            setRenaming(null);
            void run(() => api.rename(id, name));
          }}
          onRenameCancel={() => setRenaming(null)}
          recent={recent}
          onToggleFavorite={toggleFavorite}
          onReveal={revealInTree}
          smart={smart.views}
          onSmartToggle={smart.setFolderOpen}
          onSmartContextMenu={(view, x, y) => setSmartMenu({ view, x, y })}
          flash={treeFlash}
          teamAge={(id) => ageText(team?.lists.find((list) => list.id === id)?.syncedAt ?? null)}
          teamEditable={teamEditable}
        />
        <HostSearch
          query={searchText}
          matches={searchMatches}
          nodesById={nodesById}
          hostStatus={hostStatus}
          onQuery={setSearchText}
          onPick={(node) => revealInTree(node.id)}
          onShowing={setSearchOpen}
        />
        <div
          className="group/grip flex h-2.5 shrink-0 cursor-row-resize items-center justify-center border-t border-slate-600 bg-slate-800 hover:bg-sky-700"
          title={t("app.resize")}
          onPointerDown={startPanelResize}
        >
          <span className="h-1 w-12 rounded-full bg-slate-500 group-hover/grip:bg-slate-100" />
        </div>
        <button
          type="button"
          aria-expanded={panelOpen}
          className={`flex h-7 w-full shrink-0 items-center bg-slate-800/60 px-3 text-left hover:bg-slate-800 ${heading}`}
          title={panelOpen ? t("common.hide") : t("common.show")}
          onClick={() => togglePanel()}
        >
          <span className="mr-auto">{t("app.properties")}</span>
          <ChromeIcon name={panelOpen ? "down" : "right"} size={14} />
        </button>
        {panelOpen && (
          <div ref={panelRef} className="shrink-0 overflow-hidden border-t border-slate-800" style={{ height: panelHeight }}>
            {picked.size > 0 ? (
              <SelectionPanel tree={tree} ids={pickedIds} onEdit={pickedTeam ? undefined : () => setBulkOpen(true)} onRun={advanced ? () => setBulkCommand({ ids: pickedIds }) : undefined} onNetwork={advanced && hostsOf(tree, picked).some(isReadable) ? (anchor) => togglePopover("network", anchor) : undefined} onClear={clearPicked} />
            ) : selectedNode?.team ? (
              <TeamPanel key={selectedNode.id} node={selectedNode} list={nodesById.get(selectedNode.team)?.name ?? ""} revision={team} onState={setTeam} right={teamRight(selectedNode)} onEdit={selectedNode.team === selectedNode.id ? undefined : () => editTeamNode(selectedNode)} />
            ) : panelTarget && selectedNode ? (
              <NodeEditor
                key={`${selectedNode.id}:${selectedNode.name}:${selectedNode.host}:${selectedNode.port}:${selectedNode.protocol}:${selectedNode.parent}`}
                variant="panel"
                target={panelTarget}
                nodes={tree.nodes}
                modernSshOnly={settings.security.modern_ssh_only}
                folders={folderOptions}
                panels={panelNames}
                knownTags={tagNames}
                parent={selectedNode.parent}
                revision={ownTree}
                shortcutsEnabled={!editor && !overlay && !bulkOpen && !bulkCommand && !configBackup && !firewallQuery && !packetCapture && !netTool && !deviceRead && !netWhere && !portsOf && !sessionLogs && !edited}
                onClose={() => undefined}
                onSaved={(next) => {
                  setTree(next);
                  markStale(selectedNode.id);
                }}
              />
            ) : (
              <p className="p-3 text-xs text-slate-500">{t("app.select_hint")}</p>
            )}
          </div>
        )}
        </div>
      </aside>
      <div
        className={`app-grip w-1 shrink-0 cursor-col-resize border-r border-slate-800 hover:bg-sky-700 ${sidebarOpen ? "" : "hidden"}`}
        title={t("app.resize_width")}
        onPointerDown={startSidebarResize}
      />

      <main className="flex min-w-0 flex-1 flex-col">
        <div className="flex h-10 shrink-0 items-center gap-1 border-b border-slate-800 bg-slate-900 px-1.5">
          {!sidebarOpen && <IconButton icon="sidebar" label={t("app.sidebar_show")} onClick={() => setSidebarOpen(true)} />}
          {sidebarOpen && narrowSidebar && historyButtons}
          {fresh && <IconButton icon="home" label={t("start.title")} open={!active} onClick={goHome} />}
          <TabBar
            activeTab={activeTab}
            layoutKey={tabGroups.map((g) => `${g.label}${collapsedGroups.has(g.id)}${stableOrder(g.tabs).map((tb) => `${tb.key}${tb.title}${tb.status}${!!tb.logPath}${!!splitOf(splits, tb.key)}`)}`).join() + settings.general.tab_show_protocol}
            listOpen={popover?.kind === "tabs"}
            onList={(anchor) => togglePopover("tabs", anchor)}
          >
            {tabGroups.map((group) => (
              <div key={group.id} className={fresh ? "flex h-full shrink-0 items-center" : `flex h-8 shrink-0 items-center gap-0.5 rounded-lg ${group.id ? `px-1 ${group.mark ? "" : group.color.bg}` : ""}`} style={fresh ? undefined : markTint(group.mark)}>
                {group.id && <div className={`group/chip flex h-6 shrink-0 items-center whitespace-nowrap font-semibold ${fresh ? "text-xs text-slate-400" : `text-[11px] ${group.mark ? "" : group.color.text}`}`} style={markText(group.mark ?? (fresh ? tabColor(group.tabs[0]!) : null))}>
                  <button
                    type="button"
                    className="flex h-6 items-center gap-1 rounded-full px-1.5 hover:bg-slate-800"
                    title={`${group.label} — ${collapsedGroups.has(group.id) ? t("tabs.expand") : t("tabs.collapse")}`}
                    aria-expanded={!collapsedGroups.has(group.id)}
                    onClick={() => toggleGroup(group.id)}
                  >
                    <span className="max-w-32 truncate">{group.label}</span>
                    {(!fresh || collapsedGroups.has(group.id)) && <span className="rounded-full bg-slate-800 px-1.5 text-[10px] text-slate-300">{group.tabs.length}</span>}
                  </button>
                  <button
                    type="button"
                    className="rounded px-0.5 text-slate-500 opacity-0 hover:text-red-400 focus-visible:opacity-100 group-hover/chip:opacity-100"
                    title={t("tabs.close_group")}
                    aria-label={t("tabs.close_group")}
                    onClick={() => void closeTabs(group.tabs.map((t) => t.key))}
                  >
                    ×
                  </button>
                </div>}
                {!collapsedGroups.has(group.id) &&
                  group.tabs.map((tab, at) => (
                    <div
                      key={tab.key}
                      data-tab-key={tab.key}
                      role="tab"
                      aria-selected={activeTab === tab.key}
                      title={tab.title}
                      onClick={() => (tab.windowed ? focusTab(tab.key) : setActiveTab(tab.key))}
                      onPointerDown={(e) => pressTab(e, tab.key, group.id, group.tabs.map((tb) => tb.key))}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        setTabMenu({ key: tab.key, x: e.clientX, y: e.clientY });
                      }}
                      onAuxClick={(e) => e.button === 1 && closeTab(tab.key)}
                      data-status={tab.status}
                      data-on={activeTab === tab.key || undefined}
                      className={`group/tab relative flex shrink-0 items-center whitespace-nowrap text-[13px] ${fresh ? "look-tab h-full gap-2 px-3" : "h-7 gap-1.5 rounded-md px-2"} ${
                        activeTab === tab.key
                          ? "bg-slate-950 text-slate-100 shadow-sm"
                          : activeSplit && splitOf(splits, tab.key) === activeSplit
                            ? "bg-slate-950/50 text-slate-300 hover:bg-slate-800"
                            : "text-slate-400 hover:bg-slate-800"
                      } ${tabDrag?.key === tab.key ? `cursor-grabbing ring-1 ring-inset ${tabDrag.out ? "bg-sky-500/30 ring-sky-300" : "opacity-60 ring-sky-500"}` : "cursor-pointer"}`}
                      style={fresh ? lineTone(tabColor(tab)) : markTint(tabColor(tab))}
                    >
                      {fresh && <span className="tab-line pointer-events-none" />}
                      {!fresh && tabColor(tab) && <span className="pointer-events-none absolute inset-x-1 top-0 h-[3px] rounded-b" style={{ backgroundColor: tone(tabColor(tab)) ?? undefined }} />}
                      {tabDrag?.group === group.id && tabDrag.index === at && (
                        <span className={`pointer-events-none absolute inset-y-0 w-0.5 rounded bg-sky-400 ${at === 0 ? "left-0" : "-left-0.5"}`} />
                      )}
                      {tabDrag?.group === group.id && tabDrag.index === group.tabs.length && at === group.tabs.length - 1 && (
                        <span className="pointer-events-none absolute inset-y-0 right-0 w-0.5 rounded bg-sky-400" />
                      )}
                      {(!fresh || tab.status === "error") && <span className={`h-2 w-2 shrink-0 rounded-full ${STATUS_DOT[tab.status]}`} />}
                      <NodeIcon
                        icon={tab.target.kind === "node" ? nodesById.get(tab.target.id)?.icon : null}
                        protocol={tab.protocol}
                        size={13}
                        className="shrink-0 text-slate-400"
                      />
                      {settings.general.tab_show_protocol && (
                        <span className="rounded bg-slate-700/60 px-1 text-[10px] font-semibold leading-4 text-slate-300">{protocolTag(tab.protocol)}</span>
                      )}
                      <span className="max-w-40 truncate">{titleInGroup(tab.title, tab.target.docker?.host)}</span>
                      {tab.windowed && (
                        <span role="img" aria-label={t("window.tab_hint")} title={t("window.tab_hint")} className="shrink-0 text-sky-400">
                          <ChromeIcon name="window" size={12} />
                        </span>
                      )}
                      {splitOf(splits, tab.key) && (
                        <span role="img" aria-label={t("split.tab_hint", { title: tabs.find((tb) => tb.key === partnerOf(splits, tab.key))?.title ?? "" })} title={t("split.tab_hint", { title: tabs.find((tb) => tb.key === partnerOf(splits, tab.key))?.title ?? "" })} className="shrink-0 text-slate-500">
                          <ChromeIcon name={splitOf(splits, tab.key)?.direction === "column" ? "splitColumn" : "splitRow"} size={12} />
                        </span>
                      )}
                      {broadcastTargets.includes(tab) && (
                        <span role="img" aria-label={t("broadcast.tab_hint")} title={t("broadcast.tab_hint")} className="shrink-0 text-red-400">
                          <ChromeIcon name="broadcast" size={12} />
                        </span>
                      )}
                      {tab.logPath && (
                        <span role="img" aria-label={t("tabs.log_on", { path: tab.logPath })} title={t("tabs.log_on", { path: tab.logPath })} className="shrink-0 text-red-400">
                          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                            <circle cx="6" cy="6" r="5" fill="none" stroke="currentColor" strokeWidth="1.4" />
                            <circle cx="6" cy="6" r="2.4" fill="currentColor" />
                          </svg>
                        </span>
                      )}
                      <button
                        type="button"
                        className={`text-slate-500 hover:text-slate-200 ${fresh && activeTab !== tab.key ? "opacity-0 focus-visible:opacity-100 group-hover/tab:opacity-100" : ""}`}
                        title={t("tabs.close")}
                        aria-label={t("tabs.close")}
                        onClick={(e) => {
                          e.stopPropagation();
                          closeTab(tab.key);
                        }}
                      >
                        ×
                      </button>
                    </div>
                  ))}
              </div>
            ))}
          </TabBar>
          <div className="flex shrink-0 items-center gap-1">
            {broadcast.on && (
              <button
                type="button"
                title={t("broadcast.open_controls", { n: broadcastTargets.length })}
                aria-label={t("broadcast.open_controls", { n: broadcastTargets.length })}
                className="flex h-7 items-center gap-1 rounded-md bg-red-600 px-1.5 text-xs font-semibold text-white hover:bg-red-500"
                onClick={showToolList}
              >
                <ChromeIcon name="broadcast" />
                {broadcastTargets.length}
              </button>
            )}
            {portsFit && (advanced || portsShown) && <IconButton icon="ports" label={t("ports.title")} open={portsShown} onClick={() => toggleAside("ports")} />}
            {active && TERMINAL_PROTOCOLS.includes(active.protocol) && (
              <IconButton icon="commands" label={`${t("command.title")} (Ctrl+Shift+K)`} open={commandsOpen} onClick={() => toggleAside("commands")} />
            )}
            {active?.protocol === "rdp" && <IconButton icon="commands" label={t("command.title")} open={vaultShown} onClick={toggleVaultInTools} />}
            <IconButton icon="palette" label={t("settings.section.look")} open={popover?.kind === "theme"} onClick={(e) => togglePopover("theme", e.currentTarget)} />
          </div>
        </div>
        {broadcast.on && <div className="h-0.5 shrink-0 bg-red-600" />}
        {error && (
          <div className="flex items-center bg-red-950 px-3 py-1.5 text-sm text-red-300">
            <span className="mr-auto max-h-40 select-text overflow-auto whitespace-pre-wrap">{error}</span>
            <CopyButton text={error} />
            <button className="ml-1" title={t("common.close")} aria-label={t("common.close")} onClick={() => setError(null)}>×</button>
          </div>
        )}
        {notice && (
          <div className="flex items-center bg-sky-950 px-3 py-1.5 text-sm text-sky-200">
            <span className="mr-auto select-text">{notice}</span>
            <button onClick={() => setNotice(null)}>×</button>
          </div>
        )}
        {looksNew && (
          <div className="flex items-center gap-3 bg-sky-950 px-3 py-1.5 text-sm text-sky-200" data-looks-new>
            <span>{t("look.new")}</span>
            <button
              className="mr-auto shrink-0 rounded border border-sky-700 px-2 py-0.5 text-xs hover:bg-sky-900"
              onClick={() => {
                setLooksNew(false);
                setSettingsStart("look");
                setOverlay("settings");
              }}
            >
              {t("look.new_open")}
            </button>
            <button title={t("common.close")} aria-label={t("common.close")} onClick={() => setLooksNew(false)}>×</button>
          </div>
        )}
        {askAutoLock && settingsLoaded && settings.security.auto_lock_minutes === 0 && !status.passwordless && !(askEncrypt && isOldVault(status)) && (
          <AutoLockOffer
            onTurnOn={() => {
              const next = { ...settings, security: { ...settings.security, auto_lock_minutes: NEW_VAULT_AUTO_LOCK } };
              api.updateSettings(next).then(setSettings).catch((err) => setError(errorText(err)));
            }}
            onClose={() => setAskAutoLock(false)}
          />
        )}
        {bulkDone && (
          <div className="flex items-center gap-3 bg-sky-950 px-3 py-1.5 text-sm text-sky-200">
            <span>{bulkDone}</span>
            <button className="mr-auto rounded border border-sky-700 px-2 py-0.5 text-xs hover:bg-sky-900" onClick={() => void undoBulk()}>{t("bulk.undo")}</button>
            <button title={t("common.close")} aria-label={t("common.close")} onClick={() => setBulkDone(null)}>×</button>
          </div>
        )}
        {justDeleted && (
          <div className="flex items-center gap-3 bg-sky-950 px-3 py-1.5 text-sm text-sky-200" data-just-deleted>
            <span className="min-w-0 truncate">{t("deleted.done", { name: justDeleted.name })}</span>
            <button className="mr-auto shrink-0 rounded border border-sky-700 px-2 py-0.5 text-xs hover:bg-sky-900" onClick={() => void undoDelete(justDeleted)}>{t("bulk.undo")}</button>
            <button title={t("common.close")} aria-label={t("common.close")} onClick={() => setJustDeleted(null)}>×</button>
          </div>
        )}
        <div className="relative min-h-0 flex-1 overflow-hidden bg-slate-950">
          {fresh && !active && (
            <StartPage
              version={version}
              tree={tree}
              recent={recent}
              workspaces={workspaces}
              hostStatus={hostStatus}
              checking={checkRun}
              onCheck={() => (checkRun ? void api.probeStop() : void checkAll(tree.nodes, t("start.all_hosts")))}
              onOpen={(node) => void openNode(node)}
              onWorkspace={(workspace) => void openWorkspace(workspace)}
              onReveal={revealInTree}
              onSearch={() => setOverlay("palette")}
              onQuick={() => setOverlay("quick")}
              onNew={newConnection}
              onImport={() => openImport(null)}
              onVirtual={openVirtualImport}
            />
          )}
          {!fresh && !active && (
            <div className="flex h-full flex-col items-center justify-center gap-1 text-slate-500">
              <p>{t("app.empty_hint")}</p>
              <p className="text-sm">{t("app.empty_keys")}</p>
              <WorkspaceButtons workspaces={workspaces} className="mt-6 max-h-[40%] max-w-xl justify-center" onOpen={(workspace) => void openWorkspace(workspace)} />
            </div>
          )}
          {sessions.map((tab) => {
            const split = splitOf(splits, tab.key);
            const isActive = activeTab === tab.key;
            const shown = isActive || (!!split && split === activeSplit);
            // Too narrow for the file panel beside the terminal: it goes below.
            const stacked = split?.direction === "row";
            return (
            <div
              key={tab.key}
              data-pane={tab.key}
              className={`absolute inset-0 flex flex-col ${shown ? "" : "invisible"}`}
              // All terminals make room, so that switching between them resizes none.
              style={split ? paneBox(split, tab.key, vaultWidth) : TERMINAL_PROTOCOLS.includes(tab.protocol) ? { right: vaultWidth } : undefined}
              // A click or a field that takes the keyboard makes this the active one of a split.
              onPointerDownCapture={() => shown && !isActive && setActiveTab(tab.key)}
              onFocusCapture={() => shown && !isActive && setActiveTab(tab.key)}
            >
              {split && (
                <PaneHeader
                  title={tab.title}
                  address={addressOf(tab)}
                  dot={STATUS_DOT[tab.status]}
                  color={tabColor(tab)}
                  active={isActive}
                  direction={split.direction}
                  onMenu={(x, y) => setTabMenu({ key: tab.key, x, y })}
                  onTurn={() => setSplits((prev) => changeSplit(prev, tab.key, turned))}
                  onClose={() => {
                    setActiveTab(partnerOf(splits, tab.key));
                    endSplit(tab.key);
                  }}
                />
              )}
              <div className={`relative flex min-h-0 flex-1 ${stacked ? "flex-col" : ""}`}>
              <div className="min-h-0 min-w-0 flex-1">
                {tab.protocol === "web" ? (
                  <WebTab
                    key={tab.attempt}
                    target={tab.target}
                    visible={activeTab === tab.key && !dialogOpen && (nativeRdp || !(menuOpen || docker))}
                    menuOpen={menuOpen || !!docker}
                    onStatus={(s) => patchTab(tab.key, { status: s })}
                    onReconnect={() => void reconnectTab(tab)}
                    onTree={loginStored}
                    onExternal={
                      usesSharedLogin(tab)
                        ? undefined
                        : (program) => {
                            closeTab(tab.key);
                            setNotice(t("app.opened_external", { title: tab.title, program }));
                          }
                    }
                  />
                ) : DISPLAY_PROTOCOLS.includes(tab.protocol) ? (
                  <DisplayView
                    key={tab.attempt}
                    tabKey={tab.key}
                    target={tab.target}
                    visible={activeTab === tab.key}
                    exposed={activeTab === tab.key && !dialogOpen}
                    menuOpen={menuOpen || !!docker}
                    reconnectAttempts={reconnectAttempts}
                    rdp={tab.protocol === "rdp"}
                    rdpMode={tab.rdpMode}
                    onStatus={(s) => patchTab(tab.key, { status: s })}
                    onTree={loginStored}
                    onOpenMstsc={tab.protocol === "rdp" && nativeRdp && !usesSharedLogin(tab) ? () => void openInMstsc(tab) : undefined}
                    onNativeWorked={() => void rememberNativeRdp(tab)}
                    onKeepWithoutNla={tab.target.kind === "node" && !nodesById.get(tab.target.id)?.team ? () => void rememberWithoutNla(tab) : undefined}
                    onSize={(w, h) => patchTab(tab.key, { resolution: { w, h } })}
                    onSignedOut={() => {
                      closeTab(tab.key);
                      setNotice(t("app.signed_out", { title: tab.title }));
                    }}
                    onExternal={(program) => {
                      closeTab(tab.key);
                      setOpenedOutside((now) => [...now, tab]);
                      setNotice(t("app.opened_external", { title: tab.title, program }));
                    }}
                  />
                ) : tab.windowed ? (
                  <WindowedPane tabKey={tab.key} tab={windowTab(tab)} onBack={() => void takeBack(tab.key)} />
                ) : (
                  <TerminalView
                    {...terminalCallbacks(tab.key)}
                    attempt={tab.attempt}
                    handover={handovers.current.get(tab.key)}
                    target={tab.target}
                    name={[tab.title, addressOf(tab)].filter((text, at, all) => text && all.indexOf(text) === at).join(" \u00b7 ")}
                    mirrored={mirroredTo(tab.key)}
                    serial={tab.protocol === "serial" ? `${addressOf(tab)} (${serialLineOf(tab, tab.target.kind === "node" ? nodesById.get(tab.target.id) : undefined)})` : null}
                    visible={shown}
                    active={isActive}
                    exposed={isActive && !covered}
                    prefs={termPrefs}
                    log={tab.log}
                    onHandle={(handle) => {
                      handovers.current.delete(tab.key);
                      if (handle) terminals.current.set(tab.key, handle);
                      else terminals.current.delete(tab.key);
                    }}
                    onWarning={(message) => setNotice(`${tab.title}: ${message}`)}
                    onTree={loginStored}
                  />
                )}
              </div>
              {tab.sessionId && sftpShown(tab) && (
                <div className={stacked ? "h-1/2 shrink-0 border-t border-slate-800 [&>*]:w-full [&>*]:border-l-0" : "contents"}>
                <SftpPanel
                  tabKey={tab.key}
                  title={tab.title}
                  servers={sftpServers.filter((s) => s.tabKey !== tab.key)}
                  sessionId={tab.sessionId}
                  prefs={sftpPrefs}
                  hostId={tab.target.kind === "node" ? tab.target.id : null}
                  onSpeedLimit={(kb) => void saveSftp({ speed_limit_kb: kb })}
                  onBookmarks={(bookmarks) => void saveSftp({ bookmarks })}
                  savedFile={savedFile?.tabKey === tab.key ? savedFile : null}
                  onEdit={(path, file) => tab.sessionId && setEdited((now) => now ?? { sessionId: tab.sessionId!, tabKey: tab.key, title: tab.title, path, file, draft: null })}
                  onClose={() => toggleSftp(tab)}
                />
                </div>
              )}
              </div>
            </div>
            );
          })}
          {activeSplit && (
            <div
              role="separator"
              aria-orientation={activeSplit.direction === "row" ? "vertical" : "horizontal"}
              className={`absolute bg-slate-800 hover:bg-sky-700 ${activeSplit.direction === "row" ? "cursor-col-resize" : "cursor-row-resize"}`}
              style={barBox(activeSplit, vaultWidth)}
              title={t("split.resize")}
              onPointerDown={(e) => startSplitResize(e, activeSplit)}
              onDoubleClick={() => setSplits((prev) => changeSplit(prev, activeSplit.first, (now) => ({ ...now, ratio: 0.5 })))}
            />
          )}
          {commandsOpen && active && TERMINAL_PROTOCOLS.includes(active.protocol) && (
            <aside className="absolute inset-y-0 right-0 border-l border-slate-800 bg-slate-900" style={{ width: commandsWidth }}>
              <div className="absolute inset-y-0 -left-0.5 z-10 w-1.5 cursor-col-resize hover:bg-sky-600/60" onPointerDown={startCommandsResize} />
              <CommandPanel library={library} onLibrary={setLibrary} target={commandTarget} near={commandNear} onSend={sendCommand} onMany={(command) => setBulkCommand({ ids: chosenIds, command })} pick={commandPick} packChoices={settings.commands.packs} onPackChoices={changePacks} onClose={closeCommands} />
            </aside>
          )}
          {portsShown && active && (
            <aside className="absolute inset-y-0 right-0 border-l border-slate-800 bg-slate-900" style={{ width: commandsWidth }}>
              <div className="absolute inset-y-0 -left-0.5 z-10 w-1.5 cursor-col-resize hover:bg-sky-600/60" onPointerDown={startCommandsResize} />
              <PortPanel node={(active.target.kind === "node" && nodesById.get(active.target.id)) || null} tree={tree} onOpen={(node) => void openNode(node)} onWhere={(query) => setNetWhere({ query, near: nodeOfActive })} onClose={() => setPortsOpen(false)} />
            </aside>
          )}
        </div>
      </main>
      </div>
      <StatusBar
        copies={<CopyStatus tabTitle={(key) => (key === SMB_COPY ? t("smbcopy.short") : (tabs.find((tb) => tb.key === key)?.title ?? ""))} onTab={(key) => (key === SMB_COPY ? setNetTool({ kind: "smb" }) : focusTab(key))} onFetch={(key) => fetchCopied(key).catch((err) => setError(errorText(err)))} />}
        terminal={
          <TerminalStatus
            paste={pasteTab?.paste ? { title: pasteTab.title, state: pasteTab.paste, onOpen: () => focusTab(pasteTab.key) } : null}
            rollback={rollbackTab?.watch.rollback ? { rollback: rollbackTab.watch.rollback, onOpen: () => (focusTab(rollbackTab.key), rollbackTab.windowed || setRollbackOf(rollbackTab.key)) } : null}
            unsaved={settings.terminal.unsaved_warning ? (active?.watch.unsaved ?? null) : null}
            address={selectedAddress && selectedAddress.key === activeTab ? selectedAddress.address : null}
            addressItems={addressItems}
            nodes={tree.nodes}
          />
        }
        tab={statusTab}
        tabCount={tabs.length}
        broadcast={broadcast.on ? broadcastTargets.length : null}
        passwordless={status.passwordless}
        onSetPassword={() => {
          setSettingsStart("security");
          setOverlay("settings");
        }}
        update={updateNotice(update, storePhase)}
        onUpdate={() => setUpdateOpen(true)}
        onSftp={() => active && toggleSftp(active)}
        onBreak={() => active && void sendBreak(active)}
        onBulkRun={() => setBulkCommand({ ids: [], results: true })}
        onCapture={() => setPacketCapture({ id: null })}
        onConfig={(what) => setConfigBackup({ ids: [], tab: what === "changes" ? "changes" : "list", failed: what === "failed" })}
        onReadRun={(purpose) => setDeviceRead({ show: purpose === "inventory" ? "inventory" : "check", ids: [], results: true })}
        onNetRun={() => setNetWhere({})}
        onNetTool={(kind) => setNetTool({ kind })}
        logs={active && statusTab && TERMINAL_PROTOCOLS.includes(active.protocol) ? { on: active.logPath !== null, onOpen: () => setSessionLogs({ owner: { host: statusTab.host, name: active.target.kind === "node" ? nodesById.get(active.target.id)?.name : undefined } }) } : null}
        team={teamSummary(team?.lists ?? [])}
        onTeam={() => setTeamOpen({ start: null })}
        split={active && isTerminal(active) ? { on: !!activeSplit, open: popover?.kind === "split", onMenu: (anchor) => togglePopover("split", anchor) } : null}
        workspaces={{ open: popover?.kind === "workspaces", onMenu: (anchor) => togglePopover("workspaces", anchor) }}
      />

      {editor && (
        <NodeEditor
          target={editor}
          nodes={tree.nodes}
          modernSshOnly={settings.security.modern_ssh_only}
          panels={panelNames}
          knownTags={tagNames}
          onClose={() => setEditor(null)}
          onSaved={(next, id) => {
            setTree(next);
            if (editor.mode === "edit") markStale(editor.id);
            if (id) setSelected(id);
          }}
        />
      )}
      {bulkOpen && (
        <BulkEdit
          tree={ownTree}
          nodes={tree.nodes}
          ids={pickedIds}
          panels={panelNames}
          onSaved={(next, summary) => bulkSaved(next, summary, pickedIds)}
          onClose={() => setBulkOpen(false)}
        />
      )}
      {toolsOpen && <ExternalTools tools={tools} onTools={setTools} onClose={() => setToolsOpen(false)} />}
      {netTool?.kind === "monitor" && <LiveMonitor nodes={tree.nodes} targetsOf={watchTargets} onAdd={(targets) => void watch(targets)} onClose={() => setNetTool(null)} />}
      {netTool?.kind === "trace" && <RouteTrace nodes={tree.nodes} targetsOf={watchTargets} target={netTool.target ?? null} onClose={() => setNetTool(null)} />}
      {netTool?.kind === "template" && <ConfigTemplates onClose={() => setNetTool(null)} />}
      {netTool?.kind === "smb" && <SmbCopy hosts={smbHosts} start={netTool.host ?? null} showHidden={settings.sftp.show_hidden} onClose={() => setNetTool(null)} />}
      {netTool?.kind === "tftp" && <FileServer device={netTool.device ?? null} onClose={() => setNetTool(null)} />}
      {netTool?.kind === "tunnel" && <Tunnels nodes={tree.nodes} start={netTool.host ?? null} onTree={setTree} onClose={() => setNetTool(null)} />}
      {bulkCommand && (
        <BulkCommand start={bulkCommand} tree={tree} library={library} packChoices={settings.commands.packs} smart={smart.views.map((v) => v.folder)} onClose={() => setBulkCommand(null)} />
      )}
      {netWhere && (
        <NetWhere
          key={`${netWhere.query} ${netWhere.ids?.join()}`}
          start={netWhere}
          tree={tree}
          onOpen={(node) => {
            setNetWhere(null);
            void openNode(node);
          }}
          onPorts={(node) => setPortsOf(node.id)}
          onClose={() => setNetWhere(null)}
        />
      )}
      {portsOf && nodesById.has(portsOf) && (
        <PortWindow
          node={nodesById.get(portsOf)!}
          tree={tree}
          onOpen={(node) => {
            setPortsOf(null);
            setNetWhere(null);
            void openNode(node);
          }}
          onWhere={(query) => {
            const near = portsOf;
            setPortsOf(null);
            setNetWhere({ query, near });
          }}
          onClose={() => setPortsOf(null)}
        />
      )}
      {configBackup && <ConfigBackup start={configBackup} tree={tree} onClose={() => setConfigBackup(null)} />}
      {deviceRead?.show === "check" && <DeviceCheck ids={deviceRead.ids} results={deviceRead.results} tree={tree} onClose={() => setDeviceRead(null)} />}
      {deviceRead?.show === "inventory" && <Inventory ids={deviceRead.ids} results={deviceRead.results} tree={tree} onClose={() => setDeviceRead(null)} />}
      {firewallQuery && tree && <FirewallQuery start={firewallQuery} tree={tree} onClose={() => setFirewallQuery(null)} />}
      {packetCapture && tree && <PacketCapture start={packetCapture} tree={tree} onClose={() => setPacketCapture(null)} />}
      {sessionLogs && <SessionLogs owner={sessionLogs.owner} tree={tree} recording={tabs.flatMap((tb) => tb.logPath ?? [])} onClose={() => setSessionLogs(null)} />}
      {jumpQuestion && <JumpQuestion key={jumpQuestion.id} question={jumpQuestion} onAnswer={(given) => answerJump(jumpQuestion.id, given)} onTree={setTree} />}
      {newKeys && <NewKeys key={newKeys.id} question={newKeys} onAnswer={(trust) => answerNewKeys(newKeys.id, trust)} />}
      {overlay === "quick" && (
        <QuickConnect onClose={() => setOverlay(null)} onConnect={(target, title) => void openTarget(target, title, target.protocol)} />
      )}
      {overlay === "settings" && (
        <SettingsDialog teamInUse={hasTeam || teamUnread} teamAdmin={!!team?.lists.some((list) => list.isAdmin)} settings={settings} tree={ownTree} onNotice={setNotice} onSaved={setSettings} onTree={setTree} onVault={setStatus} onUpdate={showUpdate} start={settingsStart} onPreview={setPreview} onConfig={() => { setOverlay(null); setConfigBackup({ ids: [] }); }} onClose={() => setOverlay(null)} />
      )}
      {update?.store && updateOpen && (
        <StoreUpdateDialog
          update={update}
          phase={storePhase}
          sessions={tabs.length}
          onStart={() => void continueUpdate(update)}
          onDismissed={() => setUpdate({ ...update, dismissed: true })}
          onClose={() => setUpdateOpen(false)}
        />
      )}
      {update && !update.store && updateOpen && (
        <UpdateDialog
          update={update}
          phase={storePhase}
          sessions={tabs.length}
          onStart={() => void continueUpdate(update)}
          onDismissed={() => setUpdate({ ...update, dismissed: true })}
          onClose={() => setUpdateOpen(false)}
        />
      )}
      {popover && (
        <ContextMenu
          key={popover.kind}
          x={popover.x}
          y={popover.y}
          above={popover.kind === "split" || popover.kind === "workspaces"}
          items={popover.kind === "theme" ? undefined : popoverItems(popover.kind)}
          footer={popover.kind === "main" ? `RustRemote ${version}` : undefined}
          anchor={popover.anchor}
          onClose={closePopover}
        >
          {popover.kind === "theme" && <ThemeMenu look={look.id} onLook={(id) => void saveGeneral({ look: id })} value={theme} onPick={(id) => void saveGeneral({ theme: id })} />}
        </ContextMenu>
      )}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menuItems(menu.node)} onClose={closeMenu} />}
      {smartMenu && <ContextMenu x={smartMenu.x} y={smartMenu.y} items={smartMenuItems(smartMenu.view)} onClose={closeSmartMenu} />}
      {smartEdit && (
        <SmartFolderDialog
          tree={tree}
          tags={tagNames}
          folder={smartEdit.folder}
          onSaved={(list, id) => {
            smart.setList(list);
            if (!smartEdit.folder) smart.setFolderOpen(id, true);
          }}
          onClose={() => setSmartEdit(null)}
        />
      )}
      {workspaceEdit && (
        <WorkspaceDialog
          workspace={workspaceEdit.workspace}
          list={workspaces}
          current={layoutNow}
          unsaved={tabs.length - layoutNow.tabs.length}
          nodes={nodesById}
          onSaved={setWorkspaces}
          onClose={() => setWorkspaceEdit(null)}
        />
      )}
      {tagsOf && <TagDialog node={tagsOf} tags={tagNames} onSaved={setTree} onClose={() => setTagsOf(null)} />}
      {kindNode && tree && (
        <DeviceKindDialog node={kindNode} tree={tree} onSave={async (kind) => setTree(await api.setDeviceKind(kindNode.id, kind))} onClose={() => setKindFor(null)} />
      )}
      {pageOf && (
        <ManagementDialog
          name={pageOf.name}
          value={pageOf.management && !isKnownPage(pageOf.management) ? pageOf.management : ""}
          onSave={async (address) => {
            await openPage(pageOf, address);
            setPageOf(null);
          }}
          onClose={() => setPageOf(null)}
        />
      )}
      {teamOpen && team && (
        <HostNames value={(id) => nodesById.get(id)?.name}>
          <TeamDialog
            state={team}
            own={ownTree}
            start={teamOpen.start}
            manage={teamOpen.manage ?? null}
            refreshing={teamBusy}
            onRefresh={() => {
              if (hasTeam && !teamBusy) void refreshTeam();
            }}
            onState={setTeam}
            onClose={() => setTeamOpen(null)}
          />
        </HostNames>
      )}
      {teamEditor && team && (
        <NodeEditor
          target={teamEditor.target}
          nodes={tree.nodes}
          modernSshOnly={settings.security.modern_ssh_only}
          team={{
            list: teamEditor.list,
            propose: teamEditor.propose,
            onState: (next, id, sent) => {
              setTeam(next);
              if (sent) setNotice(t("team.sent"));
              else setSelected(id);
            },
          }}
          parent={teamEditor.target.mode === "create" ? teamEditor.target.parent : (nodesById.get(teamEditor.target.id)?.parent ?? null)}
          folders={teamFolders(teamEditor.list, teamEditor.target)}
          panels={panelNames}
          knownTags={tagNames}
          onClose={() => setTeamEditor(null)}
          onSaved={() => undefined}
        />
      )}
      {teamDelete && team && (
        <TeamDeleteDialog
          names={teamDelete.ids.map((id) => nodesById.get(id)?.name ?? "")}
          hosts={hostCount(tree, teamDelete.ids)}
          propose={teamDelete.propose}
          onDelete={async (note) => {
            setTeam(await api.teamNodesDelete(teamDelete.list, teamDelete.ids, hostCount(tree, teamDelete.ids), note));
            if (note !== null) setNotice(t("team.sent"));
            else {
              clearPicked();
              setSelected(null);
            }
          }}
          onClose={() => setTeamDelete(null)}
        />
      )}
      {ipScan && <IpScan start={ipScan} ownTree={ownTree} tree={tree} folder={targetFolder ?? null} onAdded={setTree} onClose={() => setIpScan(null)} />}
      {duplicates && (
        <DuplicateHosts
          tree={tree}
          onReveal={revealInTree}
          onDeleted={(after, node) => {
            nodeDeleted(after, node);
            if (selected === node.id || picked.has(node.id)) setSelected(null);
          }}
          onClose={() => setDuplicates(false)}
        />
      )}
      {deletedOpen && (
        <DeletedHosts
          onRestored={(back, entry) => nodeRestored(back, entry.name)}
          onGone={(ids) => setJustDeleted((last) => (last && ids.includes(last.entry) ? null : last))}
          onClose={() => setDeletedOpen(false)}
        />
      )}
      {docker && (
        <DockerWindow
          key={dockerKey(docker)}
          start={docker}
          scrollback={settings.terminal.scrollback}
          onOpen={(container, tab) => {
            void openTarget({ ...docker.target, docker: { ...tab, host: docker.title } }, t(tab.shell ? "docker.tab_shell" : "docker.tab_log", { name: container.name, host: docker.title }), "ssh");
          }}
          onTree={loginStored}
          onClose={() => setDocker(null)}
        />
      )}
      {linuxServices && <LinuxServices start={linuxServices} onTree={loginStored} onClose={() => setLinuxServices(null)} />}
      {windowsServer && <WindowsServer start={windowsServer} onClose={() => setWindowsServer(null)} />}
      {importAt && <VirtualImport {...importAt} tree={ownTree} onImported={setTree} onClose={() => setImportAt(null)} />}
      {menuTab && tabMenu && <ContextMenu x={tabMenu.x} y={tabMenu.y} items={tabMenuItems(menuTab)} onClose={closeTabMenu} />}
      {generator && <PasswordGeneratorDialog onClose={() => setGenerator(false)} />}
      {calc !== null && <IpCalcDialog start={calc} onClose={() => setCalc(null)} />}
      {rollbackShown?.watch.rollback && (
        <RollbackDialog
          rollback={rollbackShown.watch.rollback}
          step={() => terminals.current.get(rollbackShown.key)?.confirmStep(rollbackShown.watch.rollback!) ?? { need: "prompt" }}
          onSend={(command) => sendForRollback(rollbackShown, command)}
          onDismiss={() => {
            const { rollback } = rollbackShown.watch;
            setRollbackOf(null);
            if (!rollback) return;
            terminals.current.get(rollbackShown.key)?.dismissRollback(rollback.device);
            // The connection may be down: then only the tab remembers it.
            patchTab(rollbackShown.key, { watch: { ...rollbackShown.watch, rollback: null } });
          }}
          onClose={() => setRollbackOf(null)}
        />
      )}
      {portTest && <PortTestDialog title={portTest.title} host={portTest.host} port={portTest.port} onFirewall={askFirewall} onScan={openIpScan} onClose={() => setPortTest(null)} />}
      {shareName && <SmbShareDialog title={shareName.title} onOpen={(share) => void openShare(shareName, share)} onClose={() => setShareName(null)} />}
      {shareLogin && (
        <SmbLoginDialog
          title={sharePath(shareLogin.host, shareLogin.share)}
          username={shareLogin.username}
          domain={shareLogin.domain}
          onLogin={(creds) => loginToShare(shareLogin, shareLogin.share, creds)}
          onClose={() => setShareLogin(null)}
        />
      )}
      {edited && (
        <FileEditor
          title={edited.title}
          path={edited.path}
          file={edited.file}
          draft={edited.draft}
          fontFamily={settings.terminal.font_family}
          fontSize={settings.terminal.font_size}
          onSave={(content, lineEnding, expected, sudo) => saveEdited(edited, content, lineEnding, expected, sudo)}
          onReload={() => api.sftpReadText(edited.sessionId, edited.path)}
          draftRef={editedDraft}
          onClose={() => setEdited(null)}
        />
      )}
      {reveal && status?.unlocked && <PasswordReveal {...reveal} onClose={closeReveal} />}
      {betaNotice && !overlay && status?.unlocked && (
        <BetaStart
          notice={betaNotice}
          onBackup={() => {
            closeBetaNotice();
            openImport(null, true);
          }}
          onClose={closeBetaNotice}
        />
      )}
      {askEncrypt && !betaNotice && !overlay && isOldVault(status) && (
        <EncryptHosts
          onBackup={() => openImport(null, true)}
          onDone={(st) => {
            setStatus(st);
            setNotice(t("encrypt_hosts.done"));
          }}
          onLater={() => setAskEncrypt(false)}
        />
      )}
      {overlay === "import" && <ImportDialog tree={ownTree} folder={exportFolder} toExport={exportFirst} onClose={() => setOverlay(null)} onImported={(next, report) => {
        setTree(next);
        if (report.settings === "restored" || report.settings === "backups_off") api.getSettings().then(setSettings).catch((err) => setError(errorText(err)));
        // A backup brings its smart folders and workspaces.
        void smart.reload();
        api.workspaceList().then(setWorkspaces).catch((err) => setError(errorText(err)));
      }} />}
      {overlay === "palette" && <CommandPalette items={paletteItems} typed={typedItems} hostStatus={hostStatus} onClose={() => setOverlay(null)} />}
    </div>
    {lockScreen && <div className="fixed inset-0 z-[1000]" data-lock-screen>{lockScreen}</div>}
    </>
  );
}
