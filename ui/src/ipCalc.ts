// IP networks: mask, range, next network, smaller networks. IPv4 and IPv6 are both
// numbers here. Plain logic, also run by `npm --prefix ui test`.

export interface Network {
  /** 32 or 128. */
  bits: 32 | 128;
  prefix: number;
  /** First address. */
  start: bigint;
}

export function parseIpv4(text: string): bigint | null {
  const parts = text.split(".");
  if (parts.length !== 4 || !parts.every((p) => /^(0|[1-9]\d{0,2})$/.test(p) && Number(p) <= 255)) return null;
  return parts.reduce((sum, p) => sum * 256n + BigInt(p), 0n);
}

export function parseIpv6(text: string): bigint | null {
  let source = text;
  // The last 32 bits can be written as an IPv4 address.
  const tail = /^(.*:)(\d+\.\d+\.\d+\.\d+)$/.exec(source);
  if (tail) {
    const v4 = parseIpv4(tail[2]!);
    if (v4 === null) return null;
    source = `${tail[1]}${(v4 >> 16n).toString(16)}:${(v4 & 0xffffn).toString(16)}`;
  }
  const halves = source.split("::");
  if (halves.length > 2) return null;
  const groups = halves.map((half) => (half === "" ? [] : half.split(":")));
  const given = groups.flat();
  if (!given.every((g) => /^[0-9a-f]{1,4}$/i.test(g))) return null;
  if (halves.length === 1 ? given.length !== 8 : given.length > 7) return null;
  const all = halves.length === 1 ? given : [...groups[0]!, ...Array<string>(8 - given.length).fill("0"), ...groups[1]!];
  return all.reduce((sum, g) => sum * 65536n + BigInt(`0x${g}`), 0n);
}

/** The usual short form: the longest run of at least two zero groups is left out. */
export function formatIp(value: bigint, bits: Network["bits"]): string {
  if (bits === 32) return [24n, 16n, 8n, 0n].map((shift) => (value >> shift) & 255n).join(".");
  const groups = Array.from({ length: 8 }, (_, i) => ((value >> BigInt(112 - i * 16)) & 0xffffn).toString(16));
  let best = { at: -1, length: 1 };
  for (let at = 0; at < 8; at++) {
    let length = 0;
    while (groups[at + length] === "0") length++;
    if (length > best.length) best = { at, length };
  }
  return best.at < 0 ? groups.join(":") : `${groups.slice(0, best.at).join(":")}::${groups.slice(best.at + best.length).join(":")}`;
}

const size = (bits: number, prefix: number) => 1n << BigInt(bits - prefix);
const ALL = (1n << 32n) - 1n;

/** 22 for `255.255.252.0` and for the wildcard `0.0.3.255`. */
function maskPrefix(text: string): number | null {
  const mask = parseIpv4(text);
  if (mask === null) return null;
  for (let prefix = 0; prefix <= 32; prefix++) if (mask === ALL - (size(32, prefix) - 1n)) return prefix;
  for (let prefix = 0; prefix <= 32; prefix++) if (mask === size(32, prefix) - 1n) return prefix;
  return null;
}

/** `10.20.4.0/22`, `10.20.4.17 255.255.252.0`, `10.20.4.0 0.0.3.255`, `2001:db8::/48`. */
export function calcNetwork(text: string): Network | null {
  const m = /^([0-9a-f.:]+)(?:\s*\/\s*|\s+)([\d.]+)$/i.exec(text.trim());
  if (!m) return null;
  const v4 = parseIpv4(m[1]!);
  const value = v4 ?? parseIpv6(m[1]!);
  if (value === null) return null;
  const bits = v4 === null ? 128 : 32;
  const prefix = /^\d{1,3}$/.test(m[2]!) && text.includes("/") ? Number(m[2]) : bits === 32 ? maskPrefix(m[2]!) : null;
  if (prefix === null || prefix > bits) return null;
  return { bits, prefix, start: value - (value % size(bits, prefix)) };
}

export type CalcKey = "network" | "mask" | "wildcard" | "range" | "broadcast" | "hosts" | "next";

/** What there is to say about a network, ready to be copied. */
export function calcRows({ bits, prefix, start }: Network): { key: CalcKey; value: string }[] {
  const count = size(bits, prefix);
  const last = start + count - 1n;
  const show = (value: bigint) => formatIp(value, bits);
  // The first and the last address of an IPv4 network are not for hosts, except in the smallest two.
  const edge = bits === 32 && prefix < 31 ? 1n : 0n;
  const rows: { key: CalcKey; value: string }[] = [{ key: "network", value: `${show(start)}/${prefix}` }];
  if (bits === 32) rows.push({ key: "mask", value: show(ALL - (count - 1n)) }, { key: "wildcard", value: show(count - 1n) });
  rows.push({ key: "range", value: count === 1n ? show(start) : `${show(start + edge)} - ${show(last - edge)}` });
  if (edge) rows.push({ key: "broadcast", value: show(last) });
  rows.push({ key: "hosts", value: String(count - 2n * edge) });
  if (last + 1n < 1n << BigInt(bits)) rows.push({ key: "next", value: `${show(last + 1n)}/${prefix}` });
  return rows;
}

/** The first `limit` networks of length `prefix` inside `net`, and how many there are. */
export function splitNetwork(net: Network, prefix: number, limit: number): { networks: string[]; total: bigint } | null {
  if (!Number.isInteger(prefix) || prefix <= net.prefix || prefix > net.bits) return null;
  const total = 1n << BigInt(prefix - net.prefix);
  const step = size(net.bits, prefix);
  const networks: string[] = [];
  for (let i = 0n; i < total && i < BigInt(limit); i++) networks.push(`${formatIp(net.start + i * step, net.bits)}/${prefix}`);
  return { networks, total };
}
