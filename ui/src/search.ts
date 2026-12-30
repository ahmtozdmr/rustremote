// Text search shared by the command palette and the quick host search.
// No imports with side effects: also run by `npm --prefix ui test`.
import type { TreeNode } from "./api";

/** Case- and accent-insensitive form; Turkish İ, I, ı and i all become "i". */
export function fold(text: string): string {
  return text
    .toLowerCase()
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/\u0131/g, "i");
}

/** Subsequence fuzzy score: lower is better, `null` = no match. */
export function fuzzyScore(query: string, text: string): number | null {
  const q = fold(query);
  if (!q) return 0;
  const hay = fold(text);
  const direct = hay.indexOf(q);
  if (direct >= 0) return direct;
  let pos = -1;
  let gaps = 0;
  for (const ch of q) {
    const next = hay.indexOf(ch, pos + 1);
    if (next < 0) return null;
    gaps += next - pos - 1;
    pos = next;
  }
  return 100 + gaps;
}

/** Palette order: names, addresses and groups as typed or fuzzy, then descriptions that contain the text. */
export function paletteScore(query: string, text: string, description: string | null | undefined): number | null {
  const score = fuzzyScore(query, text);
  if (score !== null) return score;
  return fold(description ?? "").includes(fold(query)) ? 1e6 : null;
}

const NOTE_LENGTH = 300;

/** A description for a tooltip or a list row. */
export function shortNote(description: string | null): string {
  const chars = [...(description?.trim() ?? "")];
  return chars.length > NOTE_LENGTH ? `${chars.slice(0, NOTE_LENGTH).join("")}\u2026` : chars.join("");
}

/** `text` in pieces, those that match the typed `query` marked. A "#" at the start is not part of the match. */
export function matchParts(text: string, query: string): { text: string; hit: boolean }[] {
  const q = fold(query.trim().replace(/^#\s*/, ""));
  if (!q) return [{ text, hit: false }];
  // The folded text can be shorter or longer: note for each of its places where it comes from.
  const from: number[] = [];
  let folded = "";
  let at = 0;
  for (const char of text) {
    const plain = fold(char);
    for (let i = 0; i < plain.length; i++) from.push(at);
    folded += plain;
    at += char.length;
  }
  from.push(text.length);
  const out: { text: string; hit: boolean }[] = [];
  let done = 0;
  for (let hit = folded.indexOf(q); hit >= 0; hit = folded.indexOf(q, hit + q.length)) {
    const [start, end] = [from[hit]!, from[hit + q.length]!];
    if (end <= start || start < done) continue;
    if (start > done) out.push({ text: text.slice(done, start), hit: false });
    out.push({ text: text.slice(start, end), hit: true });
    done = end;
  }
  if (done < text.length || out.length === 0) out.push({ text: text.slice(done), hit: false });
  return out;
}

/** Hosts and folders whose name, address, tags or description contain `query`; names starting with it come first. "#" looks in the tags only. */
export function searchNodes(nodes: TreeNode[], query: string): TreeNode[] {
  const q = fold(query.trim());
  if (!q) return [];
  const tag = q.replace(/^#\s*/, "");
  // Every host of a tagged folder has the tag; the folder itself only its own.
  const tagged = (n: TreeNode) => !!tag && (n.isFolder ? n.ownTags : n.tags).some((have) => fold(have).includes(tag));
  const rank = (n: TreeNode): number => {
    if (q.startsWith("#")) return tagged(n) ? 5 : -1;
    const name = fold(n.name);
    const folder = n.isFolder ? 1 : 0;
    if (name.startsWith(q)) return folder;
    if (name.includes(q)) return 2 + folder;
    if (!n.isFolder && fold(n.host ?? "").includes(q)) return 4;
    if (tagged(n)) return 5;
    return fold(n.description ?? "").includes(q) ? 6 : -1;
  };
  return nodes
    .map((n) => ({ n, r: rank(n) }))
    .filter((m) => m.r >= 0)
    .sort((a, b) => a.r - b.r)
    .map((m) => m.n);
}

/** Number of hosts below every folder, subfolders included. */
export function hostCounts(nodes: TreeNode[]): Map<string, number> {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const counts = new Map<string, number>();
  for (const node of nodes) {
    if (node.isFolder) {
      if (!counts.has(node.id)) counts.set(node.id, 0);
      continue;
    }
    for (let cur = node.parent; cur; cur = byId.get(cur)?.parent ?? null) counts.set(cur, (counts.get(cur) ?? 0) + 1);
  }
  return counts;
}
