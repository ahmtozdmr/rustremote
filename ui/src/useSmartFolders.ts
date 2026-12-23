import { useCallback, useEffect, useMemo, useState } from "react";
import { api, errorText, type SmartFolder, type Tree, type TreeNode } from "./api";
import { hostSum, type FolderHealth, type HostState } from "./hostCheck";
import { smartHosts } from "./smartFolder";

const OPEN_KEY = "rustremote.tree.smartOpen";

function loadOpen(): ReadonlySet<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(OPEN_KEY) ?? "[]") as string[]);
  } catch {
    return new Set();
  }
}

/** A smart folder with the hosts that fit now. */
export interface SmartView {
  folder: SmartFolder;
  hosts: TreeNode[];
  health: FolderHealth;
  open: boolean;
}

/** The smart folders of the unlocked vault, always matched against the present tree. */
export function useSmartFolders(tree: Tree, hostStatus: Record<string, HostState>, unlocked: boolean, onError: (message: string) => void) {
  const [list, setList] = useState<SmartFolder[]>([]);
  const [open, setOpen] = useState(loadOpen);
  const reload = useCallback(() => api.smartFolderList().then(setList).catch((err) => onError(errorText(err))), [onError]);
  useEffect(() => {
    if (unlocked) void reload();
    else setList([]);
  }, [unlocked, reload]);
  const setFolderOpen = useCallback((id: string, on: boolean) => {
    setOpen((prev) => {
      const next = new Set(prev);
      if (on) next.add(id);
      else next.delete(id);
      localStorage.setItem(OPEN_KEY, JSON.stringify([...next]));
      return next;
    });
  }, []);
  const hosts = useMemo(() => smartHosts(tree, list.map((folder) => folder.query)), [tree, list]);
  const views = useMemo<SmartView[]>(
    () => list.map((folder, i) => ({ folder, hosts: hosts[i] ?? [], health: hostSum(hosts[i] ?? [], hostStatus), open: open.has(folder.id) })),
    [list, hosts, hostStatus, open],
  );
  /** Hosts on the screen because their smart folder is open. */
  const shownHosts = useMemo(() => list.flatMap((folder, i) => (open.has(folder.id) ? (hosts[i] ?? []) : [])), [list, hosts, open]);
  return { views, shownHosts, setList, reload, setFolderOpen };
}
