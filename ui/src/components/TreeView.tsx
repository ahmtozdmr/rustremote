import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { RecentEntry, Tree, TreeNode } from "../api";
import { FOUND_ROW, markText, PICKED_ROW, tone } from "../colors";
import { allChecked, anyChecked, canCheck, reachLevel, type FolderHealth, type HostState } from "../hostCheck";
import { ChromeIcon } from "../chromeIcons";
import { NodeIcon } from "../icons";
import { t, useLang } from "../i18n";
import { shortNote } from "../search";
import { lineText, protocolTag } from "../serial";
import { nodeRows, rowKey, rowOffsets, rowsBetween, rowHeight, scrollToShow, type QuickSection, type TreeRow } from "../treeRows";
import { useLook } from "../useLook";
import type { SmartView } from "../useSmartFolders";

/** Where a dragged node lands relative to the row it is over. */
type DropPos = "before" | "after" | "inside";

interface Props {
  tree: Tree;
  selected: string | null;
  /** All selected rows when there are several, else empty. */
  picked: ReadonlySet<string>;
  renaming: string | null;
  hostStatus: Record<string, HostState>;
  /** Hosts below each folder. */
  counts: Map<string, number>;
  /** Check results of the hosts below each folder. */
  health: Map<string, FolderHealth>;
  /** The hosts whose rows are on screen, once scrolling pauses. */
  onRows: (ids: string[]) => void;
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
  smart: SmartView[];
  onSmartToggle: (id: string, open: boolean) => void;
  onSmartContextMenu: (view: SmartView, x: number, y: number) => void;
  /** Row to scroll to and flash; `n` changes on every request. */
  flash: { id: string; n: number } | null;
  /** When a list of the team was last brought up to date, as text. */
  teamAge: (list: string) => string;
  /** Lists this person may change: their hosts can be dragged within the list. */
  teamEditable: ReadonlySet<string>;
}

/** Pixels drawn above and below the visible part, so that scrolling shows no gaps. */
const OVERSCAN = 336;
/** Space above and below the rows. */
const PADDING = 4;
/** The list is drawn again after scrolling this far. */
const SCROLL_STEP = 112;
const scrollStep = (top: number) => Math.floor(top / SCROLL_STEP) * SCROLL_STEP;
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
  serial: "text-orange-400",
};

const SECTION_LABELS: Record<QuickSection, string> = { favorites: "tree.favorites", recent: "tree.recent", smart: "smart.title" };

const tagLine = (tags: string[]) => tags.map((tag) => `#${tag}`).join(" ");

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
  const { fresh, cabin: twoLines } = useLook();
  const { tree, selected, picked, renaming, hostStatus, onSelect, onOpen, onMove, onToggle, onContextMenu } = props;
  const byId = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const [drop, setDrop] = useState<{ id: string; pos: DropPos } | null>(null);
  const dragging = useRef<string[] | null>(null);
  /** The row the drag started on. */
  const dragSource = useRef<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [highlight, setHighlight] = useState<string | null>(null);
  const flash = props.flash;
  const [quickCollapsed, setQuickCollapsed] = useState<Set<QuickSection>>(loadCollapsed);
  const favorites = useMemo(() => tree.nodes.filter((n) => n.isFavorite && !n.isFolder), [tree]);
  const recentNodes = useMemo(
    () => props.recent.map((r) => byId.get(r.nodeId)).filter((n): n is TreeNode => !!n && !n.isFolder),
    [props.recent, byId],
  );

  const treeRows = useMemo(() => nodeRows(tree, picked), [tree, picked]);
  const rows = useMemo(() => {
    const out: TreeRow[] = [];
    const section = (name: QuickSection, count: number, content: () => TreeRow[]) => {
      if (count === 0) return;
      const collapsed = quickCollapsed.has(name);
      out.push({ kind: "section", section: name, count, collapsed });
      if (!collapsed) out.push(...content());
      out.push({ kind: "gap" });
    };
    const quick = (owner: string, nodes: TreeNode[], depth = 0) => nodes.map((node): TreeRow => ({ kind: "quick", owner, node, depth }));
    section("favorites", favorites.length, () => quick("favorites", favorites));
    // The start page has them otherwise.
    if (!fresh) section("recent", recentNodes.length, () => quick("recent", recentNodes));
    section("smart", props.smart.length, () =>
      props.smart.flatMap(({ folder, hosts, open }): TreeRow[] => [{ kind: "smart", id: folder.id }, ...(open ? quick(folder.id, hosts, 1) : [])]),
    );
    if (out.length > 0 && treeRows.length > 0) out.push({ kind: "divider" });
    return out.concat(treeRows);
  }, [favorites, recentNodes, props.smart, quickCollapsed, treeRows, fresh]);
  const offsets = useMemo(() => rowOffsets(rows, twoLines), [rows, twoLines]);
  const layout = useRef({ rows, offsets });
  layout.current = { rows, offsets };

  const [top, setTop] = useState(0);
  const [height, setHeight] = useState(0);
  // Straight to the row, without the rows in between passing by: place and rows change before the next picture.
  useLayoutEffect(() => {
    if (!flash) return;
    const list = listRef.current;
    const { rows, offsets } = layout.current;
    const at = rows.findIndex((row) => row.kind === "node" && row.node.id === flash.id);
    if (list && at >= 0) {
      list.scrollTop = scrollToShow(offsets[at]! + PADDING, offsets[at + 1]! + PADDING, list.scrollTop, list.clientHeight);
      setTop(scrollStep(list.scrollTop));
    }
    setHighlight(flash.id);
  }, [flash]);
  // It stays marked until another row is chosen.
  useEffect(() => {
    setHighlight((id) => (id === selected ? id : null));
  }, [selected]);
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const observer = new ResizeObserver(() => setHeight(list.clientHeight));
    observer.observe(list);
    return () => observer.disconnect();
  }, []);
  const shown = rowsBetween(offsets, top - OVERSCAN, top + SCROLL_STEP + height + OVERSCAN);
  const drawn = Array.from({ length: shown.end - shown.first }, (_, i) => shown.first + i);
  // A dragged row must stay in the page, or the drag never ends; a name being typed must not get lost.
  for (const id of [dragSource.current, renaming]) {
    const at = id ? rows.findIndex((row) => row.kind === "node" && row.node.id === id) : -1;
    if (at >= 0 && (at < shown.first || at >= shown.end)) drawn.push(at);
  }

  // Without the rows drawn ahead of scrolling; a hidden tree has no height.
  const seen = height > 0 ? rowsBetween(offsets, top, top + height) : { first: 0, end: 0 };
  const seenKey = rows
    .slice(seen.first, seen.end)
    .flatMap((row) => ((row.kind === "node" || row.kind === "quick") && !row.node.isFolder ? [row.node.id] : []))
    .join(",");
  const { onRows } = props;
  useEffect(() => {
    const timer = window.setTimeout(() => onRows(seenKey ? seenKey.split(",") : []), 300);
    return () => window.clearTimeout(timer);
  }, [seenKey, onRows]);

  function toggleQuick(section: QuickSection) {
    setQuickCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(section)) next.delete(section);
      else next.add(section);
      localStorage.setItem(QUICK_COLLAPSED_KEY, JSON.stringify([...next]));
      return next;
    });
  }

  const hostTitle = (node: TreeNode) =>
    [`${node.username ? `${node.username}@` : ""}${node.port === null || node.protocol === "web" ? node.host : `${node.host}:${node.port}`}${node.serialLine ? ` · ${lineText(node.serialLine)}` : ""}`, tagLine(node.tags), shortNote(node.description)].filter(Boolean).join("\n");

  /** Compact row of a host in a section above the tree (same click flow as the tree). */
  function quickRow(node: TreeNode, depth: number) {
    const chosen = picked.has(node.id);
    const active = picked.size > 0 ? chosen : selected === node.id;
    return (
      <div
        onClick={(e) => (e.ctrlKey || e.metaKey ? props.onPick(node.id, { add: true, range: false }) : onSelect(node.id))}
        onDoubleClick={(e) => !e.ctrlKey && !e.metaKey && onOpen(node)}
        onContextMenu={(e) => {
          e.preventDefault();
          if (!chosen) onSelect(node.id);
          onContextMenu(node, e.clientX, e.clientY);
        }}
        data-quick-id={node.id}
        className={`group/q relative flex h-full cursor-pointer items-center gap-1.5 rounded pr-2 text-sm ${active ? PICKED_ROW : "hover:bg-slate-800"}`}
        style={{ paddingLeft: 20 + depth * 14 }}
        title={hostTitle(node)}
      >
        {node.color && <span className={`pointer-events-none absolute left-0 ${fresh ? "inset-y-1 w-0.5 rounded-full" : "inset-y-0 w-1"}`} style={{ backgroundColor: tone(node.color) ?? undefined }} />}
        <span className="relative inline-flex shrink-0">
          <NodeIcon icon={node.icon} protocol={node.protocol} isFolder={false} className={fresh ? "text-slate-400" : (PROTOCOL_COLORS[node.protocol] ?? "text-slate-400")} />
          {!fresh && canCheck(node) && <StatusDot state={hostStatus[node.id]} />}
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
        {fresh ? <StateColumn node={node} state={hostStatus[node.id]} /> : <span className="text-[10px] text-slate-500">{protocolTag(node.protocol)}</span>}
      </div>
    );
  }

  function sectionRow({ section, count, collapsed }: Extract<TreeRow, { kind: "section" }>) {
    return (
      <button
        className={`flex h-full w-full items-center gap-1 px-2 text-left font-semibold text-slate-400 hover:text-slate-200 ${fresh ? "text-xs" : "text-[11px] uppercase tracking-wide"}`}
        onClick={() => toggleQuick(section)}
      >
        <Chevron open={!collapsed} fresh={fresh} />
        {t(SECTION_LABELS[section])}
        <span className="ml-auto rounded bg-slate-800 px-1 text-[10px] text-slate-400">{count}</span>
      </button>
    );
  }

  function smartRow(id: string) {
    const view = props.smart.find((v) => v.folder.id === id);
    if (!view) return null;
    const { folder, hosts, open } = view;
    return (
      <div
        onClick={() => props.onSmartToggle(id, !open)}
        onContextMenu={(e) => {
          e.preventDefault();
          props.onSmartContextMenu(view, e.clientX, e.clientY);
        }}
        data-smart-id={id}
        aria-expanded={open}
        className="flex h-full cursor-pointer items-center gap-1.5 rounded px-2 text-sm hover:bg-slate-800"
        title={`${folder.name}\n${folder.query}`}
      >
        <Chevron open={open} fresh={fresh} />
        <ChromeIcon name="filter" size={14} />
        <span className="truncate">{folder.name}</span>
        <FolderCount count={hosts.length} health={open ? undefined : view.health} />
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
  const dragged = (id: string) => (picked.has(id) ? [...picked].filter((other) => byId.get(other)?.team === byId.get(id)?.team && !isList(other)) : [id]);
  const isList = (id: string) => byId.get(id)?.team === id;
  /** Nodes stay in their list, and personal ones out of all lists. */
  const fits = (ids: string[], target: TreeNode) => ids.every((id) => byId.get(id)?.team === target.team);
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

  /** A line down from every folder above the row, in the colour of that folder. */
  function guides(node: TreeNode, depth: number, active: boolean): ReactNode {
    const lines: ReactNode[] = [];
    let above = node.parent ? byId.get(node.parent) : undefined;
    for (let level = depth - 1; level >= 0 && above; level--) {
      const color = tone(above.color);
      const lit = active && level === depth - 1;
      const style = color
        ? { "--guide": color, backgroundColor: lit ? color : `color-mix(in oklab, ${color} 65%, var(--color-slate-900))` }
        : { backgroundColor: "var(--color-slate-700)" };
      lines.push(
        <span
          key={level}
          data-lit={(lit && !!color) || undefined}
          className={`tree-guide pointer-events-none absolute inset-y-0 ${color ? "w-0.5" : "w-px"}`}
          style={{ left: 14 + level * 14, ...style } as CSSProperties}
        />,
      );
      above = above.parent ? byId.get(above.parent) : undefined;
    }
    return lines;
  }

  function nodeRow({ node, depth, inside }: Extract<TreeRow, { kind: "node" }>) {
    const { id } = node;
    const isOpen = node.isFolder && node.expanded;
    const chosen = picked.has(id);
    const active = picked.size > 0 ? chosen : selected === id;
    const hint = drop?.id === id ? drop.pos : null;
    return (
        <div
          draggable={renaming !== id && (!node.team || (!isList(id) && props.teamEditable.has(node.team)))}
          onDragStart={(e) => {
            const ids = dragged(id);
            dragging.current = ids;
            dragSource.current = id;
            // text/plain too: WebView2 may drop custom MIME types between events.
            e.dataTransfer.setData("text/plain", ids.join());
            e.dataTransfer.setData(DRAG_TYPE, ids.join());
            e.dataTransfer.effectAllowed = "move";
          }}
          onDragEnd={() => {
            dragging.current = null;
            dragSource.current = null;
            setDrop(null);
          }}
          onDragOver={(e) => {
            if (dragging.current && !fits(dragging.current, node)) {
              e.stopPropagation();
              return;
            }
            if (!dragging.current || dragging.current.some((moved) => within(id, moved))) return;
            e.preventDefault();
            e.stopPropagation();
            const pos = isList(id) ? "inside" : dropPosition(e, node.isFolder);
            if (drop?.id !== id || drop.pos !== pos) setDrop({ id, pos });
          }}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDrop((d) => (d?.id === id ? null : d));
          }}
          onDrop={(e) => {
            e.preventDefault();
            e.stopPropagation();
            const pos = isList(id) ? "inside" : dropPosition(e, node.isFolder);
            setDrop(null);
            const ids = dropped(e);
            if (fits(ids, node)) applyDrop(ids, node, pos);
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
          className={`group/row relative flex h-full cursor-pointer items-center gap-1.5 rounded px-2 text-sm transition-colors duration-500 ${
            highlight === id ? FOUND_ROW : active ? PICKED_ROW : inside ? "bg-sky-900/25 hover:bg-slate-800" : "hover:bg-slate-800"
          } ${hint === "inside" ? "bg-sky-900/40 ring-1 ring-sky-500" : ""}`}
          style={{ paddingLeft: 8 + depth * 14 }}
          title={node.isFolder ? [node.name, tagLine(node.tags)].filter(Boolean).join("\n") : hostTitle(node)}
        >
          {!fresh && node.color && <span className="pointer-events-none absolute inset-y-0 left-0 w-1" style={{ backgroundColor: tone(node.color) ?? undefined }} />}
          {fresh && guides(node, depth, active)}
          {hint === "before" && <div className="pointer-events-none absolute inset-x-1 top-0 h-0.5 rounded bg-sky-400" />}
          {hint === "after" && <div className="pointer-events-none absolute inset-x-1 bottom-0 h-0.5 rounded bg-sky-400" />}
          {node.isFolder ? <Chevron open={isOpen} fresh={fresh} /> : <span className="w-3 shrink-0" />}
          <span className="relative inline-flex shrink-0" style={node.isFolder || (fresh && node.ownColor) ? markText(node.color) : undefined}>
            <NodeIcon
              icon={node.icon}
              protocol={node.protocol}
              isFolder={node.isFolder}
              className={node.isFolder ? (node.color ? "" : "text-amber-400") : fresh ? (node.ownColor && node.color ? "" : "text-slate-400") : (PROTOCOL_COLORS[node.protocol] ?? "text-slate-400")}
            />
            {!fresh && canCheck(node) && <StatusDot state={hostStatus[id]} />}
          </span>
          {renaming === id ? (
            <RenameInput initial={node.name} onDone={(v) => props.onRename(id, v)} onCancel={props.onRenameCancel} />
          ) : twoLines && !node.isFolder ? (
            <span className="flex min-w-0 flex-col">
              <span className="truncate text-[13px] leading-4">{node.name}</span>
              <span className="truncate text-[11px] leading-[14px] tabular-nums text-slate-500">{node.host}</span>
            </span>
          ) : (
            <span className={`truncate ${fresh && node.isFolder ? "font-semibold" : ""}`}>{node.name}</span>
          )}
          {node.team === id && (
            <span className="shrink-0 rounded bg-sky-900/60 px-1 text-[10px] text-sky-200" title={t("team.badge_hint", { age: props.teamAge(id) })}>
              {t("team.badge")}
            </span>
          )}
          {!node.isFolder && (
            <button
              className={`ml-auto shrink-0 px-0.5 text-xs ${node.isFavorite ? "text-amber-400" : "text-slate-500 opacity-0 hover:text-amber-300 group-hover/row:opacity-100"}`}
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
          {!node.isFolder && (fresh ? <StateColumn node={node} state={hostStatus[id]} /> : <span className="text-[10px] text-slate-500">{protocolTag(node.protocol)}</span>)}
          {node.sftpBadge && (
            <span className="rounded bg-teal-900 px-1 text-[10px] text-teal-300" title={t("editor.auto_sftp_toggle")}>
              SFTP
            </span>
          )}
        </div>
    );
  }

  function content(row: TreeRow): ReactNode {
    switch (row.kind) {
      case "section":
        return sectionRow(row);
      case "quick":
        return quickRow(row.node, row.depth);
      case "smart":
        return smartRow(row.id);
      case "node":
        return nodeRow(row);
      case "divider":
        return <div className="mx-2 border-t border-slate-800" />;
      case "gap":
        return null;
    }
  }
  /** Dropping on a row above the tree must not count as the free space below it. */
  const ignore = (e: React.DragEvent) => e.stopPropagation();

  return (
    <div
      ref={listRef}
      data-tree
      className="flex-1 overflow-y-auto"
      style={{ paddingBlock: PADDING }}
      onScroll={(e) => setTop(scrollStep(e.currentTarget.scrollTop))}
      onDragOver={(e) => {
        if (dragging.current) e.preventDefault();
      }}
      onDrop={(e) => {
        const ids = dropped(e);
        setDrop(null);
        // The empty space below belongs to the personal tree.
        if (ids.length > 0 && !ids.some((id) => byId.get(id)?.team)) onMove(ids, null, null);
      }}
    >
      {/* Only the rows on the screen are in the page; the box is as high as all of them. */}
      <div className="relative" style={{ height: offsets[rows.length] }}>
        {drawn.map((at) => {
          const row = rows[at]!;
          const free = row.kind === "node" ? undefined : ignore;
          return (
            <div key={rowKey(row, at)} className="absolute inset-x-0" style={{ top: offsets[at], height: rowHeight(row, twoLines) }} onDragOver={free} onDrop={free}>
              {content(row)}
            </div>
          );
        })}
      </div>
      {tree.roots.length === 0 && <p className="px-3 py-4 text-sm text-slate-500">{t("tree.empty")}</p>}
    </div>
  );
}

function Chevron({ open, fresh }: { open: boolean; fresh: boolean }) {
  return fresh ? (
    <span className="-mx-px flex w-3.5 shrink-0 text-slate-500">
      <ChromeIcon name={open ? "down" : "right"} size={14} />
    </span>
  ) : (
    <span className="w-3 text-slate-500">{open ? "▾" : "▸"}</span>
  );
}

const REASON_COLORS = { service: "text-amber-400", down: "text-red-400", silent: "text-slate-500" };

/** Right end of a host's row: the protocol, or what is wrong, and the dot. One column, so a dead host stands out. */
function StateColumn({ node, state }: { node: TreeNode; state: HostState | undefined }) {
  const known = state && state !== "checking" ? state.state : null;
  const level = known ? reachLevel(known) : "online";
  return (
    <>
      {known && level !== "online" ? (
        <span className={`shrink-0 text-[11px] ${REASON_COLORS[level]}`}>{t(`reach.short.${known}`)}</span>
      ) : (
        <span className="shrink-0 text-[10px] text-slate-500">{protocolTag(node.protocol)}</span>
      )}
      {canCheck(node) ? <StatusDot inline state={state} /> : <span className="w-2 shrink-0" />}
    </>
  );
}

/** What the checks of a group of hosts found, one line for each kind of result. */
export function sumLines(health: FolderHealth): string[] {
  const parts = [t("tree.sum_online", { n: health.online, total: health.total })];
  if (health.service > 0) parts.push(t("tree.sum_service", { n: health.service }));
  if (health.down > 0) parts.push(t("tree.sum_down", { n: health.down }));
  if (health.silent > 0) parts.push(t("tree.sum_silent", { n: health.silent }));
  const unchecked = health.total - health.online - health.service - health.down - health.silent;
  if (unchecked > 0) parts.push(t("tree.sum_unchecked", { n: unchecked }));
  return parts;
}

/** Hosts below a folder; a closed one also tells how many are online and whether one is not. */
function FolderCount({ count, health }: { count: number; health: FolderHealth | undefined }) {
  const base = "ml-auto shrink-0 pl-1 text-[10px] tabular-nums";
  if (!health || (!anyChecked(health) && health.silent === 0)) {
    return (
      <span className={`${base} text-slate-500`} title={t("tree.host_count", { n: count })}>
        {count}
      </span>
    );
  }
  const color = health.down > 0 ? "font-semibold text-red-400" : health.service > 0 ? "font-semibold text-amber-400" : "text-slate-500";
  return (
    <span className={`${base} ${color}`} title={sumLines(health).join("\n")}>
      {allChecked(health) ? `${health.online}/${health.total}` : count}
    </span>
  );
}

const DOT_COLORS = { online: "bg-emerald-500", service: "bg-amber-500", down: "bg-red-500", silent: "bg-slate-500/70" };

/** Online / offline / unknown dot: on the icon corner, or `inline` in a text row. */
export function StatusDot({ state, inline = false }: { state: HostState | undefined; inline?: boolean }) {
  const known = state && state !== "checking" ? state : null;
  const color = known ? DOT_COLORS[reachLevel(known.state)] : "bg-slate-500/70";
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
