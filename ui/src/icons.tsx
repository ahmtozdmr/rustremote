// Monochrome inline SVG icon set (24x24, stroke=currentColor). No network, no packages.
import type { ReactElement } from "react";
import type { Protocol } from "./api";

type Draw = ReactElement;
const T = ({ x = 12, y = 15.5, s = 7, children }: { x?: number; y?: number; s?: number; children: string }) => (
  <text x={x} y={y} fontSize={s} textAnchor="middle" fill="currentColor" stroke="none" fontWeight={700} fontFamily="sans-serif">
    {children}
  </text>
);
const box = <rect x="3" y="4" width="18" height="16" rx="2" />;
const badge = (label: string, s = 7) => (
  <>
    {box}
    <T s={s}>{label}</T>
  </>
);
const rack = (label?: string) => (
  <>
    <rect x="3" y="3" width="18" height="7" rx="1.5" />
    <rect x="3" y="14" width="18" height="7" rx="1.5" />
    <circle cx="7" cy="6.5" r="0.8" fill="currentColor" />
    <circle cx="7" cy="17.5" r="0.8" fill="currentColor" />
    {label ? <T x={15} y={8.8} s={5.5}>{label}</T> : <path d="M11 6.5h7M11 17.5h7" />}
  </>
);

export const ICON_DRAW: Record<string, Draw> = {
  // OS / virtualization
  linux: (
    <>
      <path d="M12 3c-2.5 0-3.5 2-3.5 4.5 0 1.6-.6 2.6-1.6 4-1.2 1.6-1.9 3.6-1.4 5.5h13c.5-1.9-.2-3.9-1.4-5.5-1-1.4-1.6-2.4-1.6-4C15.5 5 14.5 3 12 3z" />
      <path d="M7 21l2-4M17 21l-2-4M10.5 7.5h.01M13.5 7.5h.01M11 10h2" />
    </>
  ),
  windows: <path d="M3 5.5l7.5-1v7H3zM12 4.3L21 3v8.5h-9zM3 13h7.5v7l-7.5-1zM12 13h9v8l-9-1.3z" />,
  debian: <path d="M14.5 19.5A7.5 7.5 0 1 1 18 8.5M12 15.5a3.5 3.5 0 1 1 3-5.5c.6 1.3 0 2.8-1.4 3.2" />,
  ubuntu: (
    <>
      <circle cx="12" cy="12" r="6" />
      <circle cx="5" cy="12" r="2" />
      <circle cx="15.5" cy="6" r="2" />
      <circle cx="15.5" cy="18" r="2" />
    </>
  ),
  vmware: badge("vm", 8),
  proxmox: <path d="M4 4l16 16M20 4L4 20M4 12h3M17 12h3M12 4v3M12 17v3" />,
  nutanix: <path d="M4 12l4-7h8l4 7-4 7H8zM8 5l8 14M16 5L8 19" />,
  docker: (
    <>
      <path d="M2.5 12h17c1 0 1.8-.8 2-1.5-.8-.6-2-.6-2.6-.2C18.5 15 15 19 9 19c-4 0-6-3-6.5-7z" />
      <path d="M5 9h3v3H5zM8 9h3v3H8zM11 9h3v3h-3zM8 6h3v3H8zM11 6h3v3h-3z" />
    </>
  ),
  // Network / security
  switch: (
    <>
      <rect x="2" y="8" width="20" height="8" rx="1.5" />
      <path d="M5 12h1M8 12h1M11 12h1M14 12h1M17 12h2" />
    </>
  ),
  router: (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M12 6v4M12 14v4M6 12h4M14 12h4M10.5 7.5L12 6l1.5 1.5M10.5 16.5L12 18l1.5-1.5M7.5 10.5L6 12l1.5 1.5M16.5 10.5L18 12l-1.5 1.5" />
    </>
  ),
  firewall: <path d="M3 5h18v14H3zM3 9.7h18M3 14.3h18M9 5v4.7M15 5v4.7M6 9.7v4.6M12 9.7v4.6M18 9.7v4.6M9 14.3V19M15 14.3V19" />,
  fortigate: (
    <>
      <path d="M3 4h7v4H3zM14 4h7v4h-7zM3 10h7v4H3zM14 10h7v4h-7zM3 16h7v4H3zM14 16h7v4h-7z" />
    </>
  ),
  f5: (
    <>
      <circle cx="12" cy="12" r="9" />
      <T y={15.5} s={8}>f5</T>
    </>
  ),
  vpn: (
    <>
      <rect x="5" y="11" width="14" height="10" rx="2" />
      <path d="M8 11V8a4 4 0 0 1 8 0v3M12 15v2" />
    </>
  ),
  wifi: <path d="M2.5 9a14 14 0 0 1 19 0M5.5 12.5a9.5 9.5 0 0 1 13 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01" />,
  // Hardware / management
  server: rack(),
  dell: (
    <>
      <circle cx="12" cy="12" r="9" />
      <T y={14.5} s={6.5}>DELL</T>
    </>
  ),
  idrac: rack("iD"),
  hpe: (
    <>
      <rect x="4" y="7" width="16" height="10" rx="1" />
      <T y={14.8} s={6.5}>HPE</T>
    </>
  ),
  ilo: rack("iLO"),
  storage: (
    <>
      <ellipse cx="12" cy="6" rx="7" ry="2.5" />
      <path d="M5 6v12c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5V6M5 12c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5" />
    </>
  ),
  nas: (
    <>
      <rect x="5" y="3" width="14" height="18" rx="2" />
      <path d="M8 7h8M8 11h8M8 15h8M12 18.5h.01" />
    </>
  ),
  // General / protocol
  web: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M3 12h18M12 3c2.5 2.5 3.8 5.5 3.8 9s-1.3 6.5-3.8 9c-2.5-2.5-3.8-5.5-3.8-9S9.5 5.5 12 3z" />
    </>
  ),
  ssh: (
    <>
      {box}
      <path d="M7 9.5l3 2.5-3 2.5M12 15h5" />
    </>
  ),
  rdp: (
    <>
      <rect x="3" y="4" width="18" height="12" rx="1.5" />
      <path d="M8 20h8M12 16v4" />
    </>
  ),
  vnc: (
    <>
      <rect x="3" y="4" width="18" height="12" rx="1.5" />
      <path d="M8 20h8M12 16v4M9 7.5l3 5 3-5" />
    </>
  ),
  sftp: (
    <>
      <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
      <path d="M12 10v7M9.5 12.5L12 10l2.5 2.5" />
    </>
  ),
  serial: (
    <>
      <path d="M4.6 7h14.8a1.6 1.6 0 0 1 1.5 2l-1.7 6.8a1.6 1.6 0 0 1-1.5 1.2H6.3a1.6 1.6 0 0 1-1.5-1.2L3.1 9a1.6 1.6 0 0 1 1.5-2z" />
      <path d="M8 10.5h.01M12 10.5h.01M16 10.5h.01M10 13.8h.01M14 13.8h.01" strokeWidth={2.4} />
    </>
  ),
  database: (
    <>
      <ellipse cx="12" cy="5.5" rx="7" ry="2.5" />
      <path d="M5 5.5v13c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5v-13M5 10c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5M5 14.5c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5" />
    </>
  ),
  folder: <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />,
};

export const ICON_GROUPS: { labelKey: string; names: string[] }[] = [
  { labelKey: "icons.os", names: ["linux", "windows", "debian", "ubuntu", "vmware", "proxmox", "nutanix", "docker"] },
  { labelKey: "icons.network", names: ["switch", "router", "firewall", "fortigate", "f5", "vpn", "wifi"] },
  { labelKey: "icons.hardware", names: ["server", "dell", "idrac", "hpe", "ilo", "storage", "nas"] },
  { labelKey: "icons.general", names: ["web", "ssh", "rdp", "vnc", "sftp", "serial", "database", "folder"] },
];

export function defaultIcon(protocol: Protocol | undefined, isFolder = false): string {
  if (isFolder) return "folder";
  switch (protocol) {
    case "rdp":
      return "rdp";
    case "vnc":
      return "vnc";
    case "web":
      return "web";
    case "sftp":
      return "sftp";
    case "serial":
      return "serial";
    default:
      return "ssh";
  }
}

export function Icon({ name, size = 14, className = "" }: { name: string; size?: number; className?: string }) {
  const draw = ICON_DRAW[name] ?? ICON_DRAW.ssh;
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.7}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={`shrink-0 ${className}`}
      aria-hidden="true"
    >
      {draw}
    </svg>
  );
}

export function NodeIcon({
  icon,
  protocol,
  isFolder,
  size,
  className,
}: {
  icon?: string | null;
  protocol?: Protocol;
  isFolder?: boolean;
  size?: number;
  className?: string;
}) {
  const name = icon && ICON_DRAW[icon] ? icon : defaultIcon(protocol, isFolder);
  return <Icon name={name} size={size} className={className} />;
}
