// MAC and IP addresses in selected text. Plain logic, also run by `npm --prefix ui test`.
import type { TreeNode } from "./api";
import { calcNetwork, parseIpv4, parseIpv6 } from "./ipCalc.ts";

export type Address =
  /** Twelve small hex digits. */
  { kind: "mac"; mac: string } | { kind: "ip"; ip: string; port: number | null; /** With a mask or prefix: the text for the calculator. */ network: string | null };

const PAIRS = /^[0-9a-f]{1,2}([:-])[0-9a-f]{1,2}(?:\1[0-9a-f]{1,2}){4}$/i;
const FOURS = /^[0-9a-f]{4}([.:-])[0-9a-f]{4}\1[0-9a-f]{4}$/i;
const SIXES = /^[0-9a-f]{6}-[0-9a-f]{6}$/i;

function readMac(text: string): string | null {
  if (PAIRS.test(text)) {
    const mac = text.toLowerCase().split(/[:-]/).map((p) => p.padStart(2, "0")).join("");
    return mac;
  }
  if (FOURS.test(text) || SIXES.test(text)) return text.replace(/[.:-]/g, "").toLowerCase();
  // Without separators a number or a date looks the same.
  return /^[0-9a-f]{12}$/i.test(text) && /[a-f]/i.test(text) && /\d|(.)\1/.test(text) ? text.toLowerCase() : null;
}

/** The one address a selection consists of, null for any other text. */
export function readAddress(selected: string): Address | null {
  if (selected.length > 200) return null;
  const text = selected.trim().replace(/^[([{<"',;]+|[)\]}>"',;.]+$/g, "");
  const mac = readMac(text);
  if (mac) return { kind: "mac", mac };
  const ip = (value: string, port: number | null, network: string | null): Address => ({ kind: "ip", ip: value, port, network });
  if (parseIpv4(text) !== null || (/^[0-9a-f]*:[0-9a-f:.]*[0-9a-f]$/i.test(text) && parseIpv6(text) !== null)) return ip(text, null, null);
  const withPort = /^([\d.]+):(\d{1,5})$/.exec(text);
  if (withPort && parseIpv4(withPort[1]!) !== null && Number(withPort[2]) > 0 && Number(withPort[2]) < 65536) return ip(withPort[1]!, Number(withPort[2]), null);
  return calcNetwork(text) ? ip(/^[0-9a-f.:]+/i.exec(text)![0], null, text) : null;
}

const cut = (mac: string, length: number, separator: string) => mac.match(new RegExp(`.{${length}}`, "g"))!.join(separator);

/** Linux, Cisco, Huawei, Windows, and without separators. */
export function macForms(mac: string): string[] {
  return [cut(mac, 2, ":"), cut(mac, 4, "."), cut(mac, 4, "-"), cut(mac.toUpperCase(), 2, "-"), mac];
}

/** Why a MAC address has no maker: made up by the device itself, or not of one device. */
export function macNote(mac: string): "broadcast" | "multicast" | "local" | null {
  if (mac === "ffffffffffff") return "broadcast";
  const first = parseInt(mac.slice(0, 2), 16);
  return first & 1 ? "multicast" : first & 2 ? "local" : null;
}

/** Name of the maker in the list of `scripts/oui.mjs`; smaller makers share a prefix and have longer ones. */
export function findMaker(list: string, mac: string): string | null {
  for (const length of [9, 7, 6]) {
    const prefix = mac.slice(0, length).toUpperCase();
    for (let at = list.indexOf(prefix); at >= 0; at = list.indexOf(prefix, at + 1)) {
      if (!/[\t,]/.test(list[at - 1] ?? "") || !/[,\n]/.test(list[at + length] ?? "\n")) continue;
      const start = list.lastIndexOf("\n", at) + 1;
      const tab = list.indexOf("\t", start);
      // A name can contain a comma and something like a prefix.
      if (tab < at) return list.slice(start, tab);
    }
  }
  return null;
}

/** Host name or address of a stored host, which can be a web address, without port and brackets. */
export function bareHost(stored: string): string {
  const host = stored.trim().replace(/^[a-z]+:\/\//i, "").replace(/\/.*$/, "");
  return /^\[(.*)\]/.exec(host)?.[1] ?? (host.split(":").length === 2 ? host.split(":")[0]! : host);
}

/**
 * Meant as an IP address, but none: `10.8.0.298`, `10,8,0,5`, `2001:db8::g`. Host
 * names stay free, no name consists of numbers and dots. Like `broken_ip` in address.rs.
 */
export function brokenIp(stored: string): boolean {
  const bare = bareHost(stored.trim().replace(/^([a-z]+:\/\/)?[^/?#]*@/i, "$1").replace(/[?#].*$/, ""));
  if (bare.includes(":")) return parseIpv6(bare.replace(/%.+$/, "")) === null;
  return /^[\d.,\s]+$/.test(bare) && /\d/.test(bare) && /[.,]/.test(bare) && parseIpv4(bare) === null;
}

/** Connections to this address, also those that store it in a web address. */
export function hostsAt(nodes: TreeNode[], ip: string): TreeNode[] {
  const wanted = parseIpv4(ip) ?? parseIpv6(ip);
  return nodes.filter((node) => {
    if (node.isFolder || !node.host) return false;
    const bare = bareHost(node.host);
    return (ip.includes(":") ? parseIpv6(bare) : parseIpv4(bare)) === wanted && wanted !== null;
  });
}

/** This computer itself, such as a port forwarded through SSH: nothing crosses a network. */
export function isThisComputer(host: string): boolean {
  const name = host.trim().replace(/^\[(.*)\]$/, "$1").toLowerCase();
  const v4 = parseIpv4(name);
  return name === "localhost" || (v4 !== null && Number(v4) >>> 24 === 127) || parseIpv6(name) === 1n;
}
