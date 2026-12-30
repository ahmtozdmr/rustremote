// The network adapter that leads to a host, for the status bar.
import type { NetworkWay } from "./api";
import type { ChromeIconName } from "./chromeIcons";

type Translate = (key: string, vars?: Record<string, string>) => string;

const ICONS: Record<NetworkWay["kind"], ChromeIconName | null> = {
  wired: "cable",
  wifi: "wifi",
  mobile: "mobile",
  vpn: "shield",
  other: "network",
  // Nothing leaves this computer.
  this_computer: null,
  no_route: "noWay",
  name_not_found: "noWay",
};

/** Null = nothing to show. */
export const wayIcon = (way: NetworkWay): ChromeIconName | null => ICONS[way.kind];

/** Adapter, device and own address, one per line; `jump` = name of the jump server the adapter leads to. */
export function wayText(way: NetworkWay, jump: string | null, t: Translate): string {
  const lines =
    "name" in way
      ? [`${t(`status.way.${way.kind}`)}: ${way.name || way.description}`, way.name && way.description !== way.name ? way.description : "", t("status.way.own", { address: way.address })]
      : [t(`status.way.${way.kind}`)];
  if (jump) lines.push(t("status.way.jump", { name: jump }));
  return lines.filter(Boolean).join("\n");
}
