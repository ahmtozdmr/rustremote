import type { DeviceColumns, DeviceImportItem, DeviceImportPreview, DeviceList, DeviceLogin, LoginProtocol } from "./api";

export const LOGIN_PROTOCOLS: LoginProtocol[] = ["ssh", "web", "rdp", "vnc"];

type Entry = DeviceList["entries"][number];

/** Address of an entry as one text: `192.0.2.5 (pve1)`. */
export function deviceName(e: Pick<DeviceLogin, "ip" | "host">): string {
  return e.ip && e.host ? `${e.ip} (${e.host})` : (e.ip ?? e.host ?? "");
}

/** Entries whose address, user or protocol contains every word of `query`. */
export function filterDevices<T extends Pick<Entry, "ip" | "host" | "username" | "protocol">>(list: T[], query: string): T[] {
  const words = query.toLocaleLowerCase("en").split(/\s+/).filter(Boolean);
  if (words.length === 0) return list;
  return list.filter((e) => {
    const text = [e.ip, e.host, e.username, e.protocol].join(" ").toLocaleLowerCase("en");
    return words.every((word) => text.includes(word));
  });
}

/** The columns are enough to read logins from the file. */
export function mapComplete(map: DeviceColumns): boolean {
  return map.password !== null && (map.ip !== null || map.host !== null);
}

/** Value of the protocol selection: a column, one protocol for all rows, or neither. */
export function protocolChoice(map: DeviceColumns): string {
  return map.protocol !== null ? `c${map.protocol}` : (map.all ?? "");
}

export function withProtocolChoice(map: DeviceColumns, choice: string): DeviceColumns {
  const column = /^c(\d+)$/.exec(choice);
  if (column) return { ...map, protocol: Number(column[1]), all: null };
  return { ...map, protocol: null, all: LOGIN_PROTOCOLS.find((p) => p === choice) ?? null };
}

/** Lists the preview can show. */
export const PREVIEW_TABS = ["new", "changed", "conflict", "repeated", "no_host", "check", "same", "missing", "skipped"] as const;
export type PreviewTab = (typeof PREVIEW_TABS)[number];

export function previewItems(preview: DeviceImportPreview, tab: PreviewTab): DeviceImportItem[] {
  switch (tab) {
    case "new":
    case "changed":
    case "same":
    case "conflict":
      return preview.items.filter((i) => i.status === tab);
    case "repeated":
      return preview.items.filter((i) => i.repeated);
    case "no_host":
      return preview.items.filter((i) => i.hosts === 0);
    case "check":
      return preview.items.filter((i) => i.number || i.spaces);
    default:
      return [];
  }
}

export function previewCount(preview: DeviceImportPreview, tab: PreviewTab): number {
  if (tab === "missing") return preview.missing.length;
  if (tab === "skipped") return preview.skipped.length;
  return previewItems(preview, tab).length;
}
