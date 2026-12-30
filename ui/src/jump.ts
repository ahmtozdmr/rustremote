// Hosts that are reached through another SSH server.
import type { TreeNode } from "./api";

/** An SSH host that others can be reached through. */
const canJump = (node: TreeNode): boolean => !node.isFolder && (node.protocol === "ssh" || node.protocol === "sftp") && !!node.host?.trim();

/** Where this computer itself connects to for `node`: the first jump server, or the host. Null when one is gone. */
export function firstStop(node: TreeNode, byId: ReadonlyMap<string, TreeNode>): TreeNode | null {
  const seen = new Set<string>();
  let at = node;
  while (at.jump) {
    const next = byId.get(at.jump);
    if (!next || seen.has(at.id)) return null;
    seen.add(at.id);
    at = next;
  }
  return at;
}

/**
 * Hosts to offer as the jump server of `target` (null = a folder or a new
 * host): not itself and none that is reached through it. A list of a team only
 * knows its own hosts.
 */
export function jumpChoices(nodes: TreeNode[], target: string | null, list?: string): TreeNode[] {
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const goesThrough = (node: TreeNode): boolean => {
    const seen = new Set<string>();
    for (let at: TreeNode | undefined = node; at && !seen.has(at.id); at = byId.get(at.jump ?? "")) {
      if (at.id === target) return true;
      seen.add(at.id);
    }
    return false;
  };
  return nodes.filter((node) => canJump(node) && (!list || node.team === list) && !(target && goesThrough(node)));
}
