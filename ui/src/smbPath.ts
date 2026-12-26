// Paths in the shares of one server, for the copy between two servers. Plain logic, also run by `npm --prefix ui test`.
import { isShareName } from "./shareName.ts";

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const parts = (path: string) => path.split("\\").filter(Boolean);

/** `root` is `\\server`: there are the shares, not files. */
export const isServerRoot = (root: string, path: string): boolean => same(path.replace(/\\+$/, ""), root);

/**
 * What a person types into the path field of the server `root` (`\\server`):
 * a whole path, a path from the share on (`Logs\2026`), or a drive of the server
 * (`D:\Data`). Null when it leads somewhere else.
 */
export function serverPath(root: string, typed: string): string | null {
  const text = typed.trim().replaceAll("/", "\\");
  let rest = parts(text);
  if (text.startsWith("\\\\")) {
    if (!rest[0] || !same(`\\\\${rest[0]}`, root)) return null;
    rest = rest.slice(1);
  }
  if (rest.length === 0) return root;
  const drive = /^([a-z]):$/i.exec(rest[0]);
  if (drive) rest[0] = `${drive[1].toUpperCase()}$`;
  if (!isShareName(rest[0]) || rest.some((part) => part === "." || part === "..")) return null;
  return [root, ...rest].join("\\");
}

/** The folder above; the shares above a share. */
export function serverParent(root: string, path: string): string | null {
  if (isServerRoot(root, path)) return null;
  const rest = parts(path).slice(1, -1);
  return [root, ...rest].join("\\");
}

/** Why the chosen entries of folder `from` cannot be copied into folder `to`; null when they can. */
export function copyProblem(from: string, chosen: { path: string; is_dir: boolean }[], to: string): "same_folder" | "into_itself" | null {
  const flat = (path: string) => parts(path).join("\\").toLowerCase();
  if (flat(from) === flat(to)) return "same_folder";
  return chosen.some((entry) => entry.is_dir && `${flat(to)}\\`.startsWith(`${flat(entry.path)}\\`)) ? "into_itself" : null;
}
