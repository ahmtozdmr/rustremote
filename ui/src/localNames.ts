// Paths on this computer, and names from a server made safe for them. Plain logic, also run by `npm --prefix ui test`.

/** `C:\x` or `\\server\share`: everything else is a path with slashes. */
export function isWindowsPath(path: string): boolean {
  return /^[a-z]:|^\\\\/i.test(path);
}

/** Whether files saved to `dir` land on Windows; without a folder the browser knows. */
export function savesOnWindows(dir: string | null): boolean {
  return dir ? isWindowsPath(dir) : navigator.platform.startsWith("Win");
}

export function localJoin(dir: string, name: string): string {
  const sep = isWindowsPath(dir) ? "\\" : "/";
  return dir.endsWith(sep) || (sep === "\\" && dir.endsWith("/")) ? `${dir}${name}` : `${dir}${sep}${name}`;
}

const encode = (text: string) => [...text].map((c) => `%${c.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")}`).join("");

/** Names Windows gives to devices, whatever the extension. */
const DEVICE = /^(con|prn|aux|nul|com[0-9]|lpt[0-9])(?=$|\.)/i;

/**
 * A file name of the server as a name of one local entry. A server may send any
 * name, `..\..\x` too: what could leave the folder or is not allowed here is
 * written as `%XX`, the way WinSCP does it.
 */
export function localName(name: string, windows: boolean): string {
  if (!windows) return /^\.{0,2}$/.test(name) ? encode(name) || "%" : name.replace(/[/\0]/g, encode);
  const safe = name
    // eslint-disable-next-line no-control-regex
    .replace(/[<>:"/\\|?*\x00-\x1f]/g, encode)
    // Windows drops dots and spaces at the end without a word.
    .replace(/[. ]+$/, encode)
    .replace(DEVICE, (device) => `${device.slice(0, -1)}${encode(device.slice(-1))}`);
  return safe || "%";
}

/**
 * Local names for the entries of remote folders. On Windows `Makefile` and
 * `makefile` are one file: the second one gets a number.
 */
export function localNamer(windows: boolean): (dir: string, name: string) => string {
  const used = new Set<string>();
  return (dir, name) => {
    const safe = localName(name, windows);
    if (!windows) return safe;
    const dot = safe.lastIndexOf(".");
    const [stem, ext] = dot > 0 ? [safe.slice(0, dot), safe.slice(dot)] : [safe, ""];
    let result = safe;
    for (let n = 2; used.has(`${dir}/${result}`.toLowerCase()); n++) result = `${stem} (${n})${ext}`;
    used.add(`${dir}/${result}`.toLowerCase());
    return result;
  };
}
