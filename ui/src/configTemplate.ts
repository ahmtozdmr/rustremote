// Configurations from a template and a table: one text per row.
// Plain logic, also run by `npm --prefix ui test`.
import { commandParams, fillCommand, type CommandValues } from "./commands.ts";
import { fold } from "./search.ts";

/** A cell; null = a date, an error or another value that Excel shows differently. */
export type Cell = string | null;

export interface Table {
  /** Titles of the first row. */
  columns: string[];
  rows: Cell[][];
}

export const EMPTY_TABLE: Table = { columns: [], rows: [] };

/** `Yönetim IP` and `{{yonetim_ip}}` are the same name. */
export const keyOf = (name: string): string =>
  fold(name)
    .replace(/[^\p{L}\p{N}]+/gu, "_")
    .replace(/^_|_$/g, "");

/** The first row holds the titles; empty rows and columns without a title and content are left out. */
export function toTable(cells: Cell[][]): Table {
  const filled = cells.filter((row) => row.some((cell) => cell === null || cell.trim() !== ""));
  const [head = [], ...rows] = filled;
  const width = Math.max(0, ...filled.map((row) => row.length));
  const keep = Array.from({ length: width }, (_, i) => i).filter((i) => filled.some((row) => row[i] === null || !!row[i]?.trim()));
  return {
    columns: keep.map((i) => head[i]?.trim() ?? ""),
    rows: rows.map((row) => keep.map((i) => (row[i] === null ? null : (row[i] ?? "").trim()))),
  };
}

/** Cells copied from Excel (tabs), or CSV text with `;` or `,`. */
export function parsePasted(text: string): Cell[][] {
  const first = text.split(/\r?\n/, 1)[0] ?? "";
  const separator = ["\t", ";", ","].find((c) => first.includes(c)) ?? "\t";
  const rows: string[][] = [[]];
  let cell = "";
  let quoted = false;
  const endCell = () => {
    rows.at(-1)!.push(cell);
    cell = "";
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (quoted) {
      if (c !== '"') cell += c;
      else if (text[i + 1] === '"') cell += text[++i];
      else quoted = false;
    } else if (c === '"' && cell === "") quoted = true;
    else if (c === separator) endCell();
    else if (c === "\n") {
      endCell();
      rows.push([]);
    } else if (c !== "\r") cell += c;
  }
  if (cell || rows.at(-1)!.length > 0) endCell();
  return rows.filter((row) => row.length > 0);
}

export type Problem =
  /** Variables of the template without a value in this row. */
  | { kind: "missing"; names: string[] }
  /** Cells whose content cannot be taken over, such as dates. */
  | { kind: "unreadable"; names: string[] }
  /** Cells with a line break or another control character. */
  | { kind: "control"; names: string[] };

export interface Config {
  /** Place in the table, from 1; the titles do not count. */
  row: number;
  /** Name of the device, for the list and the file. */
  name: string;
  /** The finished text; null while something is missing. */
  text: string | null;
  problems: Problem[];
}

export interface Result {
  configs: Config[];
  /** Variables no column is named after and that have no default. */
  noColumn: string[];
  /** Columns the template does not use. */
  unused: string[];
  /** Titles that occur twice; the first one counts. */
  doubled: string[];
  /** Two devices with one name or address: usually a copied row. */
  repeated: { column: string; value: string; rows: number[] }[];
  /** The template has `{{` that is no variable. */
  broken: string | null;
}

const NAME_KEYS = ["ad", "adi", "isim", "cihaz", "cihaz_adi", "sysname", "hostname", "host_name", "name", "device", "host", "switch"];
const UNIQUE = /(^|_)(ip|adres|address|ad|adi|isim|sysname|hostname|name|host|serial|seri|mac)(_|$)/;
/** Addresses many devices share. */
const SHARED = /(^|_)(gw|gateway|gecidi|ntp|dns|syslog|log|radius|tacacs|snmp|server|sunucu|maske|mask|netmask|vlan|domain|tftp|dhcp)(_|$)/;
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/;

/** Column that names the devices: a usual title, else the first one. */
export function nameColumn(columns: string[]): number {
  const keys = columns.map(keyOf);
  for (const wanted of NAME_KEYS) if (keys.includes(wanted)) return keys.indexOf(wanted);
  return 0;
}

/** Fill the template once for every row. A row with a gap gives no text at all. */
export function generate(template: string, table: Table, nameAt = nameColumn(table.columns)): Result {
  const params = commandParams(template);
  const keys = table.columns.map(keyOf);
  const columnOf = new Map(params.map((p) => [p.name, keys.indexOf(keyOf(p.name))]));
  const used = new Set(columnOf.values());
  const leftOver = /\{\{[^\n]{0,30}/.exec(fillCommand(template, Object.fromEntries(params.map((p) => [p.name, "x"]))));

  const configs = table.rows.map((cells, i): Config => {
    const values: CommandValues = {};
    const missing: string[] = [];
    const unreadable: string[] = [];
    const control: string[] = [];
    for (const param of params) {
      const at = columnOf.get(param.name) ?? -1;
      const cell = at < 0 ? "" : (cells[at] ?? (cells[at] === null ? null : ""));
      if (cell === null) unreadable.push(param.name);
      else if (CONTROL.test(cell)) control.push(param.name);
      else if (!cell && param.fallback === null) missing.push(param.name);
      else values[param.name] = cell;
    }
    const problems: Problem[] = [];
    if (missing.length > 0) problems.push({ kind: "missing", names: missing });
    if (unreadable.length > 0) problems.push({ kind: "unreadable", names: unreadable });
    if (control.length > 0) problems.push({ kind: "control", names: control });
    const name = cells[nameAt]?.replace(new RegExp(CONTROL, "g"), " ") || String(i + 1);
    return { row: i + 1, name, text: problems.length > 0 || leftOver ? null : fillCommand(template, values), problems };
  });

  const repeated = table.columns.flatMap((column, at) => {
    const key = keys[at]!;
    if (!UNIQUE.test(key) || SHARED.test(key)) return [];
    const rows = new Map<string, number[]>();
    table.rows.forEach((cells, i) => {
      const value = cells[at];
      if (value) rows.set(value.toLowerCase(), [...(rows.get(value.toLowerCase()) ?? []), i + 1]);
    });
    return [...rows].filter(([, list]) => list.length > 1).map(([value, list]) => ({ column, value, rows: list }));
  });
  return {
    configs,
    noColumn: params.filter((p) => columnOf.get(p.name) === -1 && p.fallback === null).map((p) => p.name),
    unused: table.columns.filter((column, i) => column && !used.has(i) && i !== nameAt),
    doubled: [...new Set(table.columns.filter((column, i) => column && keys.indexOf(keys[i]!) !== i))],
    repeated,
    broken: leftOver?.[0] ?? null,
  };
}

/** File name of a device's configuration, without what Windows refuses. */
export function fileNameOf(name: string): string {
  const clean = name
    .replace(/[<>:"/\\|?*\u0000-\u001f]/g, "-")
    .replace(/[. ]+$/, "")
    .trim()
    .slice(0, 100);
  // `CON.txt` is a device for Windows, not a file.
  return !clean || /^(con|prn|aux|nul|com\d|lpt\d)$/i.test(clean) ? `_${clean}` : clean;
}

export const SAMPLE = {
  text: "hostname {{ad}}\n!\ninterface Vlan{{vlan=10}}\n ip address {{ip}} {{maske=255.255.255.0}}\n no shutdown\n!\nip default-gateway {{gw}}\n",
  table: "ad\tip\tgw\tvlan\nSW-KAT1\t10.20.4.11\t10.20.4.1\t20\nSW-KAT2\t10.20.4.12\t10.20.4.1\t\n",
};
