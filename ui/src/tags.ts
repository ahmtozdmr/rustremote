// Tags of hosts and folders. Plain logic, also run by `npm --prefix ui test`.
import type { TreeNode } from "./api";

/** What makes two tags the same; `tag_key` in crates/core/src/tags.rs does the same. */
export const tagKey = (tag: string): string => tag.toLowerCase().replaceAll("\u0307", "").replaceAll("\u0131", "i");

export const hasTag = (tags: string[], tag: string): boolean => tags.some((have) => tagKey(have) === tagKey(tag));

/** Tags in a typed text, separated by commas or the like. */
export function splitTags(text: string): string[] {
  const out: string[] = [];
  for (const part of text.split(/[,;|]/)) {
    // The backend cleans tags the same way.
    const tag = part.replace(/[#+*"\p{Cc}]/gu, " ").replace(/\s+/g, " ").trim().slice(0, 40).trimEnd();
    if (tag && !hasTag(out, tag)) out.push(tag);
  }
  return out;
}

/** Tags in a form: the finished ones and what is still being typed. */
export interface TagDraft {
  tags: string[];
  text: string;
}

/** All tags of a form; typed text counts without Enter too. */
export function draftTags({ tags, text }: TagDraft): string[] {
  return [...tags, ...splitTags(text).filter((tag) => !hasTag(tags, tag))];
}

/** Every tag in use, the most frequent first. */
export function knownTags(nodes: TreeNode[]): string[] {
  const seen = new Map<string, { tag: string; count: number }>();
  for (const node of nodes)
    for (const tag of node.ownTags) {
      const entry = seen.get(tagKey(tag));
      if (entry) entry.count += 1;
      else seen.set(tagKey(tag), { tag, count: 1 });
    }
  return [...seen.values()].sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag)).map((entry) => entry.tag);
}
