// Tabs and splits as a layout that can be stored and opened again.
// Plain logic, also run by `npm --prefix ui test`.
import type { Layout, LayoutTab, Target, Workspace } from "./api";
import type { Split } from "./split";
import { tagKey } from "./tags.ts";

interface OpenTab {
  key: string;
  target: Target;
  sftpOpen: boolean;
  status: "connecting" | "connected" | "closed" | "error";
}

/** The open tabs as a layout. Quick connections belong to no saved host and are left out. */
export function layoutOf(tabs: OpenTab[], splits: Split[], activeTab: string | null): Layout {
  const places = new Map<string, number>();
  const kept: LayoutTab[] = [];
  for (const tab of tabs) {
    // A container may be gone by then, and a log or shell in it is a thing of the moment.
    if (tab.target.kind !== "node" || tab.target.docker) continue;
    places.set(tab.key, kept.length);
    kept.push({ node: tab.target.id, management: !!tab.target.management, sftp: tab.sftpOpen });
  }
  return {
    tabs: kept,
    splits: splits.flatMap(({ first, second, direction, ratio }) => {
      const a = places.get(first);
      const b = places.get(second);
      return a === undefined || b === undefined ? [] : [{ first: a, second: b, direction, ratio }];
    }),
    active: activeTab === null ? null : (places.get(activeTab) ?? null),
  };
}

/** The layout with only the tabs `keep` accepts; a split needs both of its tabs. */
export function filterLayout(layout: Layout, keep: (tab: LayoutTab, at: number) => boolean): Layout {
  const places = new Map<number, number>();
  const tabs = layout.tabs.filter((tab, at) => {
    if (!keep(tab, at)) return false;
    places.set(at, places.size);
    return true;
  });
  return {
    tabs,
    splits: layout.splits.flatMap((split) => {
      const first = places.get(split.first);
      const second = places.get(split.second);
      return first === undefined || second === undefined ? [] : [{ ...split, first, second }];
    }),
    active: layout.active === null ? null : (places.get(layout.active) ?? null),
  };
}

/**
 * The open tab that already shows this tab of a layout: a connected one before
 * a dropped one. `taken`: tabs that stand for another entry of the layout.
 */
export function openTabFor<T extends OpenTab>(tabs: T[], wanted: LayoutTab, taken: ReadonlySet<string>): T | null {
  const own = tabs.filter((tab) => tab.target.kind === "node" && tab.target.id === wanted.node && !!tab.target.management === wanted.management && !tab.target.docker && !taken.has(tab.key));
  return own.find((tab) => tab.status === "connecting" || tab.status === "connected") ?? own[0] ?? null;
}

/** The workspace with this name, whatever its case. */
export function workspaceNamed(list: Workspace[], name: string): Workspace | null {
  return list.find((workspace) => tagKey(workspace.name) === tagKey(name.trim())) ?? null;
}
