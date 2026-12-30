// Line icons of the app chrome (16x16 look, stroke=currentColor).
import type { ReactElement } from "react";

const DRAW = {
  home: <path d="M4 11l8-7 8 7M6 9.5V20h12V9.5" />,
  sliders: <path d="M4 7h8M18 7h2M4 17h2M12 17h8M15 4.5v5M9 14.5v5" />,
  lock: (
    <>
      <rect x="5" y="11" width="14" height="9" rx="2" />
      <path d="M8 11V8a4 4 0 0 1 8 0v3" />
    </>
  ),
  menu: <path d="M4 7h16M4 12h16M4 17h16" />,
  sidebar: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M9.5 4v16" />
    </>
  ),
  left: <path d="M14.5 6l-6 6 6 6" />,
  right: <path d="M9.5 6l6 6-6 6" />,
  down: <path d="M6 9.5l6 6 6-6" />,
  servers: (
    <>
      <rect x="4" y="4" width="16" height="6.5" rx="1.5" />
      <rect x="4" y="13.5" width="16" height="6.5" rx="1.5" />
      <path d="M7.5 7.25h.01M7.5 16.75h.01" />
    </>
  ),
  bolt: <path d="M13 3L5.5 13.5H12L11 21l7.5-10.5H12z" />,
  plus: <path d="M12 5v14M5 12h14" />,
  search: (
    <>
      <circle cx="11" cy="11" r="6.5" />
      <path d="M16 16l4.5 4.5" />
    </>
  ),
  filter: <path d="M4 5h16l-6.2 7.3v5.4l-3.6 1.8v-7.2z" />,
  ports: <path d="M4.5 4.5h15v10.5h-3v3h-2.5v2h-4v-2H7.5v-3h-3zM8.5 4.5v3.5M12 4.5v3.5M15.5 4.5v3.5" />,
  refresh: <path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4v4.5H15" />,
  collapse: <path d="M7 4l5 5 5-5M7 20l5-5 5 5" />,
  expand: <path d="M7 9l5-5 5 5M7 15l5 5 5-5" />,
  palette: (
    <>
      <path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.3 0 1.9-.9 1.6-2-.4-1.5.5-2.5 2-2.5h2a2.9 2.9 0 0 0 2.9-2.9C20.5 7.5 16.7 3.5 12 3.5z" />
      <path d="M8 12h.01M10 8h.01M14.5 8h.01" />
    </>
  ),
  splitRow: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M12 4v16" />
    </>
  ),
  window: (
    <>
      <path d="M11 5H6a2.5 2.5 0 0 0-2.5 2.5v10A2.5 2.5 0 0 0 6 20h10a2.5 2.5 0 0 0 2.5-2.5v-5" />
      <path d="M14.5 4H20v5.5M20 4l-8.5 8.5" />
    </>
  ),
  windowBack: (
    <>
      <path d="M11 5H6a2.5 2.5 0 0 0-2.5 2.5v10A2.5 2.5 0 0 0 6 20h10a2.5 2.5 0 0 0 2.5-2.5v-5" />
      <path d="M17 12.5h-5.5V7M11.5 12.5L20 4" />
    </>
  ),
  splitColumn: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M3 12h18" />
    </>
  ),
  workspaces: (
    <>
      <rect x="7.5" y="4" width="13.5" height="11" rx="2" />
      <path d="M16.5 19.5H5.5a2.5 2.5 0 0 1-2.5-2.5V9" />
    </>
  ),
  close: <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />,
  commands: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M7 9.5l3 2.5-3 2.5M12.5 15h4" />
    </>
  ),
  log: (
    <>
      <path d="M6 3.5h8.5L19 8v12.5H6z" />
      <path d="M9 10h6M9 13.5h6M9 17h4" />
    </>
  ),
  team: (
    <>
      <circle cx="9" cy="8" r="3.2" />
      <path d="M3.5 19.5a5.5 5.5 0 0 1 11 0M15.5 5.1a3.2 3.2 0 0 1 0 5.8M17.3 14.4a5.5 5.5 0 0 1 3.2 5.1" />
    </>
  ),
  broadcast: (
    <>
      <circle cx="12" cy="12" r="1.8" />
      <path d="M8 16a5.7 5.7 0 0 1 0-8M16 8a5.7 5.7 0 0 1 0 8M5.2 18.8a9.6 9.6 0 0 1 0-13.6M18.8 5.2a9.6 9.6 0 0 1 0 13.6" />
    </>
  ),
  // The way to a host, see networkWay.ts.
  cable: (
    <>
      <rect x="4" y="4" width="16" height="12" rx="2" />
      <path d="M8.5 4v4M12 4v4M15.5 4v4M12 16v5" />
    </>
  ),
  wifi: <path d="M3 9.5a13 13 0 0 1 18 0M6.3 13a8.2 8.2 0 0 1 11.4 0M9.5 16.4a3.6 3.6 0 0 1 5 0M12 19.5h.01" />,
  mobile: <path d="M5 19.5v-3M10 19.5v-6.5M15 19.5V9M20 19.5V4.5" />,
  shield: <path d="M12 3l7.5 2.8v5.4c0 4.6-3 8-7.5 9.8-4.5-1.8-7.5-5.2-7.5-9.8V5.8z" />,
  network: (
    <>
      <rect x="9" y="3.5" width="6" height="5" rx="1" />
      <rect x="3" y="15.5" width="6" height="5" rx="1" />
      <rect x="15" y="15.5" width="6" height="5" rx="1" />
      <path d="M12 8.5V12M6 15.5V12h12v3.5" />
    </>
  ),
  noWay: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M6 6l12 12" />
    </>
  ),
} satisfies Record<string, ReactElement>;

export type ChromeIconName = keyof typeof DRAW;

export function ChromeIcon({ name, size = 16 }: { name: ChromeIconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className="shrink-0"
    >
      {DRAW[name]}
    </svg>
  );
}

interface ButtonProps {
  icon: ChromeIconName;
  label: string;
  disabled?: boolean;
  /** Menu trigger state (sets aria-expanded). */
  open?: boolean;
  onClick: (e: React.MouseEvent<HTMLButtonElement>) => void;
}

/** Icon-only 28px button; `label` is both tooltip and accessible name. */
export function IconButton({ icon, label, disabled, open, onClick }: ButtonProps) {
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      aria-expanded={open}
      disabled={disabled}
      onClick={onClick}
      className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-slate-400 hover:bg-slate-800 hover:text-slate-200 disabled:pointer-events-none disabled:opacity-40 ${
        open ? "bg-slate-800 text-slate-200" : ""
      }`}
    >
      <ChromeIcon name={icon} />
    </button>
  );
}
