// Imported hosts whose file names no protocol RustRemote has: the port decides, or the person, once per port.

/** What such a host becomes; "http" and "https" are web pages. */
export type PortTarget = "ssh" | "rdp" | "vnc" | "http" | "https";

export const PORT_TARGETS: { id: PortTarget; label: string }[] = [
  { id: "ssh", label: "SSH" },
  { id: "rdp", label: "RDP" },
  { id: "vnc", label: "VNC" },
  { id: "https", label: "Web (https)" },
  { id: "http", label: "Web (http)" },
];

export interface PortGroup {
  /** 0: the file has no port either. */
  port: number;
  target: PortTarget;
  /** The port says what it is. */
  known: boolean;
  hosts: number;
  /** The first few hosts. */
  names: string[];
}

export type PortChoices = Record<number, PortTarget>;

export const targetOf = (group: PortGroup, choices: PortChoices): PortTarget => choices[group.port] ?? group.target;

/** The same protocol for all ports that say nothing. */
export function chooseUnknown(groups: PortGroup[], choices: PortChoices, target: PortTarget): PortChoices {
  return { ...choices, ...Object.fromEntries(groups.filter((g) => !g.known).map((g) => [g.port, target])) };
}

/** What the unknown ports have in common, "" when they differ. */
export function unknownChoice(groups: PortGroup[], choices: PortChoices): PortTarget | "" {
  const targets = new Set(groups.filter((g) => !g.known).map((g) => targetOf(g, choices)));
  return targets.size === 1 ? [...targets][0] : "";
}

/** Hosts and ports per protocol, for the result. */
export function converted(groups: PortGroup[]): { target: PortTarget; hosts: number; ports: number[] }[] {
  return PORT_TARGETS.map(({ id }) => {
    const own = groups.filter((g) => g.target === id);
    return { target: id, hosts: own.reduce((n, g) => n + g.hosts, 0), ports: own.map((g) => g.port) };
  })
    .filter((c) => c.hosts > 0)
    .sort((a, b) => b.hosts - a.hosts);
}
