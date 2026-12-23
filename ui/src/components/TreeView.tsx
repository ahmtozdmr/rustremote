import { useEffect, useMemo, useRef, useState } from "react";
import type { PingResult, RecentEntry, Tree, TreeNode } from "../api";
import { markText, tone } from "../colors";
import { reachLevel, type FolderHealth, type HostState } from "../hostCheck";
import { NodeIcon } from "../icons";
import { t, useLang } from "../i18n";

/** Where a dragged node lands relative to the row it is over. */
type DropPos = "before" | "after" | "inside";

interface Props {
  tree: Tree;
  selected: string | null;
  /** All selected rows when there are several, else empty. */
  picked: ReadonlySet<string>;
  renaming: string | null;
  pings: Record<string, PingResult>;
  hostStatus: Record<string, HostState>;
  /** Hosts below each folder. */
  counts: Map<string, number>;
  /** Check results of the hosts below each folder. */
  health: Map<string, FolderHealth>;
  onSelect: (id: string) => void;
  /** Click with Ctrl (`add`) or Shift (`range`). */
  onPick: (id: string, how: { add: boolean; range: boolean }) => void;
  onOpen: (node: TreeNode) => void;
  /** `index` is the gap in the parent's current child list; `null` appends. */
  onMove: (ids: string[], parent: string | null, index: number | null) => void;
  onToggle: (id: string, expanded: boolean) => void;
  onContextMenu: (node: TreeNode, x: number, y: number) => void;
  onRename: (id: string, name: string) => void;
  onRenameCancel: () => void;
  /** Recently connected hosts, newest first. */
  recent: RecentEntry[];
  onToggleFavorite: (node: TreeNode) => void;
  /** Show a host's place in the tree (expand parents, select, scroll). */
  onReveal: (id: string) => void;
  /** Row to scroll to and flash; `n` changes on every request. */
  flash: { id: string; n: number } | null;
}

type QuickSection = "favorites" | "recent";
const QUICK_COLLAPSED_KEY = "rustremote.tree.quickCollapsed";

function loadCollapsed(): Set<QuickSection> {
  try {
    return new Set(JSON.parse(localStorage.getItem(QUICK_COLLAPSED_KEY) ?? "[]") as QuickSection[]);
  } catch {
    return new Set();
  }
}

const PROTOCOL_COLORS: Record<string, string> = {
  ssh: "text-emerald-400",
  sftp: "text-teal-400",
  telnet: "text-amber-400",
  rdp: "text-sky-400",
  vnc: "text-violet-400",
  web: "text-pink-400",
};

const DRAG_TYPE = "text/rustremote-node";

function dropPosition(e: React.DragEvent, isFolder: boolean): DropPos {
  const rect = e.currentTarget.getBoundingClientRect();
  const ratio = (e.clientY - rect.top) / rect.height;
  if (isFolder) {
    if (ratio < 0.25) return "before";
    if (ratio > 0.75) return "after";
    return "inside";
  }
  return ratio < 0.5 ? "before" : "after";
}

function RenameInput({ initial, onDone, onCancel }: { initial: string; onDone: (v: string) => void; onCancel: () => void }) {
  const ref = useRef<HTMLInputElement>(null);
  const finished = useRef(false);
  useEffect(() => {
    ref.current?.focus();
    ref.current?.select();
  }, []);
  function finish(commit: boolean) {
    if (finished.current) return;
    finished.current = true;
    const value = ref.current?.value.trim() ?? "";
    if (commit && value && value !== initial) onDone(value);
    else onCancel();
  }
  return (
    <input
      ref={ref}
      defaultValue={initial}
      className="min-w-0 flex-1 rounded border border-sky-500 bg-slate-950 px-1 text-sm outline-none"
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(true);
        else if (e.key === "Escape") finish(false);
      }}
      onBlur={() => finish(true)}
    />
  );
}

export default function TreeView(props: Props) {
  useLang();
  const { tree, selected, picked, renaming, pings, hostStatus, onSelect, onOpen, onMove, onToggle, onContextMenu } = props;
  const byId = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const [drop, setDrop] = useState<{ id: string; pos: DropPos } | null>(null);
  const dragging = useRef<string[] | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [highlight, setHighlight] = useState<string | null>(null);
  const flash = props.flash;
  useEffect(() => {
    if (!flash) return;
    // Wait a frame so freshly expanded parents are rendered.
    const raf = requestAnimationFrame(() => {
      const row = listRef.current?.querySelector(`[data-tree-id="${flash.id}"]`);
      row?.scrollIntoView({ block: "center", behavior: "smooth" });
    });
    setHighlight(flash.id);
    const timer = window.setTimeout(() => setHighlight(null), 1800);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(timer);
    };
  }, [flash]);
  const [quickCollapsed, setQuickCollapsed] = useState<Set<QuickSection>>(loadCollapsed);
  const favorites = useMemo(() => tree.nodes.filter((n) => n.isFavorite && !n.isFolder), [tree]);
  const recentNodes = useMemo(
    () => props.recent.map((r) => byId.get(r.nodeId)).filter((n): n is TreeNode => !!n && !n.isFolder),
    [props.recent, byId],
  );

  function toggleQuick(section: QuickSection) {
    setQuickCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(section)) next.delete(section);
      else next.add(section);
      localStorage.setItem(QUICK_COLLAPSED_KEY, JSON.stringify([...next]));
      return next;
    });
  }

  /** Compact row in the Favorites / Recent sections (same click flow as the tree). */
  function quickRow(node: TreeNode, section: QuickSection) {
    const active = selected === node.id;
    return (
      <div
        key={`${section}-${node.id}`}
        onClick={() => onSelect(node.id)}
        onDoubleClick={() => onOpen(node)}
        onContextMenu={(e) => {
          e.preventDefault();
          onSelect(node.id);
          onContextMenu(node, e.clientX, e.clientY);
        }}
        className={`group/q relative flex cursor-pointer items-center gap-1.5 rounded py-0.5 pl-5 pr-2 text-sm ${active ? "bg-sky-900/60" : "hover:bg-slate-800"}`}
        title={`${node.username ? `${node.username}@` : ""}${node.protocol === "web" ? node.host : `${node.host}:${node.port}`}`}
      >
        {node.color && <span className="pointer-events-none absolute inset-y-0 left-0 w-1" style={{ backgroundColor: tone(node.color) ?? undefined }} />}
        <span className="relative inline-flex shrink-0">
          <NodeIcon icon={node.icon} protocol={node.protocol} isFolder={false} className={PROTOCOL_COLORS[node.protocol] ?? "text-slate-400"} />
          {node.host && <StatusDot state={hostStatus[node.id]} />}
        </span>
        <span className="truncate">{node.name}</span>
        <button
          className="ml-auto shrink-0 px-0.5 text-xs text-slate-500 opacity-0 hover:text-sky-300 group-hover/q:opacity-100"
          title={t("palette.reveal")}
          onClick={(e) => {
            e.stopPropagation();
            props.onReveal(node.id);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          ⌖
        </button>
        <span className="text-[10px] uppercase text-slate-500">{node.protocol}</span>
      </div>
    );
  }

  function quickSection(section: QuickSection, label: string, nodes: TreeNode[]) {
    if (nodes.length === 0) return null;
    const collapsed = quickCollapsed.has(section);
    return (
      <div className="mb-1">
        <button
          className="flex w-full items-center gap-1 px-2 py-0.5 text-left text-[11px] uppercase tracking-wide text-slate-500 hover:text-slate-300"
          onClick={() => toggleQuick(section)}
        >
          <span className="w-3">{collapsed ? "▸" : "▾"}</span>
          {label}
          <span className="ml-auto rounded bg-slate-800 px-1 text-[9px] text-slate-400">{nodes.length}</span>
        </button>
        {!collapsed && nodes.map((n) => quickRow(n, section))}
      </div>
    );
  }

  /** True when `id` is `ancestor` or lies below it (a folder can't go into itself). */
  function within(id: string, ancestor: string): boolean {
    for (let cur: string | null = id; cur; cur = byId.get(cur)?.parent ?? null) {
      if (cur === ancestor) return true;
    }
    return false;
  }

  /** A selected row takes the whole selection along. */
  const dragged = (id: string) => (picked.has(id) ? [...picked] : [id]);
  const dropped = (e: React.DragEvent) => dragging.current ?? e.dataTransfer.getData(DRAG_TYPE).split(",").filter(Boolean);

  function applyDrop(ids: string[], target: TreeNode, pos: DropPos) {
    if (ids.length === 0 || ids.some((id) => within(target.id, id))) return;
    if (pos === "inside") {
      onMove(ids, target.id, null);
      if (!target.expanded) onToggle(target.id, true);
      return;
    }
    const parent = target.parent;
    const siblings = parent ? (byId.get(parent)?.children ?? []) : tree.roots;
    const idx = siblings.indexOf(target.id);
    onMove(ids, parent, pos === "before" ? idx : idx + 1);
  }

  /** `inside`: a folder above is selected, so this row is changed with it. */
  function renderNode(id: string, depth: number, inside = false) {
    const node = byId.get(id);
    if (!node) return null;
    const isOpen = node.isFolder && node.expanded;
    const chosen = picked.has(id);
    const active = picked.size > 0 ? chosen : selected === id;
    const hint = drop?.id === id ? drop.pos : null;
    const ping = pings[id];
    return (
      <div key={id}>
        <div
          draggable={renaming !== id}
          onDragStart={(e) => {
            const ids = dragged(id);
            dragging.current = ids;
            // text/plain too: WebView2 may drop custom MIME types between events.
            e.dataTransfer.setData("text/plain", ids.join());
            e.dataTransfer.setData(DRAG_TYPE, ids.join());
            e.dataTransfer.effectAllowed = "move";
          }}
          onDragEnd={() => {
            dragging.current = null;
            setDrop(null);
          }}
          onDragOver={(e) => {
            if (!dragging.current || dragging.current.some((moved) => within(id, moved))) return;
            e.preventDefault();
            e.stopPropagation();
            const pos = dropPosition(e, node.isFolder);
            if (drop?.id !== id || drop.pos !== pos) setDrop({ id, pos });
          }}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDrop((d) => (d?.id === id ? null : d));
          }}
          onDrop={(e) => {
            e.preventDefault();
            e.stopPropagation();
            const pos = dropPosition(e, node.isFolder);
            setDrop(null);
            applyDrop(dropped(e), node, pos);
          }}
          // Shift+click would mark the text between the two rows.
          onMouseDown={(e) => e.shiftKey && e.preventDefault()}
          onClick={(e) => {
            const add = e.ctrlKey || e.metaKey;
            if (add || e.shiftKey) {
              props.onPick(id, { add, range: e.shiftKey });
              return;
            }
            onSelect(id);
            if (node.isFolder) onToggle(id, !node.expanded);
          }}
          onDoubleClick={(e) => !node.isFolder && !e.ctrlKey && !e.metaKey && !e.shiftKey && onOpen(node)}
          onContextMenu={(e) => {
            e.preventDefault();
            if (!chosen) onSelect(id);
            onContextMenu(node, e.clientX, e.clientY);
          }}
          data-tree-id={id}
          aria-selected={active}
          className={`group/row relative flex cursor-pointer items-center gap-1.5 rounded px-2 py-1 text-sm transition-colors duration-500 ${
            active ? "bg-sky-900/60" : inside ? "bg-sky-900/25 hover:bg-slate-800" : "hover:bg-slate-800"
          } ${hint === "inside" ? "bg-sky-900/40 ring-1 ring-sky-500" : ""} ${highlight === id ? "bg-amber-500/25 ring-1 ring-amber-400" : ""}`}
          style={{ paddingLeft: 8 + depth * 14 }}
          title={node.isFolder ? node.name : `${node.username ? `${node.username}@` : ""}${node.protocol === "web" ? node.host : `${node.host}:${node.port}`}`}
        >
          {node.color && <span className="pointer-events-none absolute inset-y-0 left-0 w-1" style={{ backgroundColor: tone(node.color) ?? undefined }} />}
          {hint === "before" && <div className="pointer-events-none absolute inset-x-1 top-0 h-0.5 rounded bg-sky-400" />}
          {hint === "after" && <div className="pointer-events-none absolute inset-x-1 bottom-0 h-0.5 rounded bg-sky-400" />}
          {node.isFolder ? (
            <span className="w-3 text-slate-500">{isOpen ? "▾" : "▸"}</span>
          ) : (
            <span className="w-3" />
          )}
          <span className="relative inline-flex shrink-0" style={node.isFolder ? markText(node.color) : undefined}>
            <NodeIcon
              icon={node.icon}
              protocol={node.protocol}
              isFolder={node.isFolder}
              className={node.isFolder ? (node.color ? "" : "text-amber-400") : PROTOCOL_COLORS[node.protocol] ?? "text-slate-400"}
            />
            {!node.isFolder && node.host && <StatusDot state={hostStatus[id]} />}
          </span>
          {renaming === id ? (
            <RenameInput initial={node.name} onDone={(v) => props.onRename(id, v)} onCancel={props.onRenameCancel} />
          ) : (
            <span className="truncate">{node.name}</span>
          )}
          {ping && (
            <span
              className={`ml-1 shrink-0 rounded px-1 text-[9px] ${PING_COLORS[reachLevel(ping.state)]}`}
              title={`${ping.host}:${ping.port}: ${t(`reach.${ping.state}`)}`}
            >
              {ping.state === "online" ? `${ping.latencyMs} ms` : t("tree.closed")}
            </span>
          )}
          {!node.isFolder && (
            <button
              className={`ml-auto shrink-0 px-0.5 text-xs ${node.isFavorite ? "text-amber-400" : "text-slate-600 opacity-0 hover:text-amber-300 group-hover/row:opacity-100"}`}
              title={node.isFavorite ? t("tree.unfavorite") : t("tree.favorite")}
              onClick={(e) => {
                e.stopPropagation();
                props.onToggleFavorite(node);
              }}
              onDoubleClick={(e) => e.stopPropagation()}
            >
              {node.isFavorite ? "★" : "☆"}
            </button>
          )}
          {node.isFolder && (
            <FolderCount count={props.counts.get(id) ?? 0} health={isOpen ? undefined : props.health.get(id)} />
          )}
          {!node.isFolder && <span className="text-[10px] uppercase text-slate-500">{node.protocol}</span>}
          {node.sftpBadge && (
            <span className="rounded bg-teal-900 px-1 text-[9px] text-teal-300" title={t("editor.auto_sftp_toggle")}>
              SFTP
            </span>
          )}
        </div>
        {isOpen && node.children.map((child) => renderNode(child, depth + 1, inside || chosen))}
      </div>
    );
  }

  return (
    <div
      ref={listRef}
      data-tree
      className="flex-1 overflow-y-auto py-1"
      onDragOver={(e) => {
        if (dragging.current) e.preventDefault();
      }}
      onDrop={(e) => {
        const ids = dropped(e);
        setDrop(null);
        if (ids.length > 0) onMove(ids, null, null);
      }}
    >
      {quickSection("favorites", t("tree.favorites"), favorites)}
      {quickSection("recent", t("tree.recent"), recentNodes)}
      {(favorites.length > 0 || recentNodes.length > 0) && tree.roots.length > 0 && <div className="mx-2 mb-1 border-t border-slate-800" />}
      {tree.roots.length === 0 && <p className="px-3 py-4 text-sm text-slate-500">{t("tree.empty")}</p>}
      {tree.roots.map((id) => renderNode(id, 0))}
    </div>
  );
}

const PING_COLORS = {
  online: "bg-emerald-900 text-emerald-300",
  service: "bg-amber-900 text-amber-300",
  down: "bg-red-900 text-red-300",
};

/** Hosts below a folder; a closed one also tells how many are online and whether one is not. */
function FolderCount({ count, health }: { count: number; health: FolderHealth | undefined }) {
  const answers = health ? health.online + health.service + health.down : 0;
  const base = "ml-auto shrink-0 pl-1 text-[10px] tabular-nums";
  if (!health || answers === 0) {
    return (
      <span className={`${base} text-slate-600`} title={t("tree.host_count", { n: count })}>
        {count}
      </span>
    );
  }
  const parts = [t("tree.sum_online", { n: health.online, total: health.total })];
  if (health.service > 0) parts.push(t("tree.sum_service", { n: health.service }));
  if (health.down > 0) parts.push(t("tree.sum_down", { n: health.down }));
  if (answers < health.total) parts.push(t("tree.sum_unchecked", { n: health.total - answers }));
  const color = health.down > 0 ? "font-semibold text-red-400" : health.service > 0 ? "font-semibold text-amber-400" : "text-slate-500";
  return (
    <span className={`${base} ${color}`} title={parts.join("\n")}>
      {health.online}/{health.total}
    </span>
  );
}

const DOT_COLORS = { online: "bg-emerald-500", service: "bg-amber-500", down: "bg-red-500" };

/** Online / offline / unknown dot: on the icon corner, or `inline` in a text row. */
export function StatusDot({ state, inline = false }: { state: HostState | undefined; inline?: boolean }) {
  const known = state && state !== "checking" ? state : null;
  const color = known ? DOT_COLORS[reachLevel(known.state)] : "bg-slate-500";
  const title = known
    ? `${t(`reach.${known.state}`)}${known.latencyMs !== null ? ` (${known.latencyMs} ms)` : ""}`
    : state === "checking"
      ? t("tree.checking")
      : t("tree.unchecked");
  return (
    <span
      className={`h-2 w-2 rounded-full ${inline ? "shrink-0" : "absolute -bottom-0.5 -right-1 ring-2 ring-slate-900"} ${color} ${state === "checking" ? "animate-pulse" : ""}`}
      title={title}
      aria-label={title}
    />
  );
}
