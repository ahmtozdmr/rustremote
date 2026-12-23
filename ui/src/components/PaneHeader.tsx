import { IconButton } from "../chromeIcons";
import { markText, markTint } from "../colors";
import { t } from "../i18n";
import type { SplitDirection } from "../split";

interface Props {
  title: string;
  /** Shown beside the title when it says something else. */
  address: string;
  /** Class of the status dot. */
  dot: string;
  /** Colour mark of the host. */
  color: string | null | undefined;
  /** The keyboard goes to this terminal. */
  active: boolean;
  direction: SplitDirection;
  onMenu: (x: number, y: number) => void;
  onTurn: () => void;
  /** Take this terminal out of view; its tab stays open. */
  onClose: () => void;
}

/** Line above each terminal of a split: which host it is and whether it has the keyboard. */
export default function PaneHeader({ title, address, dot, color, active, direction, onMenu, onTurn, onClose }: Props) {
  return (
    <div
      data-pane-header
      className={`relative flex h-6 shrink-0 items-center gap-1.5 overflow-hidden whitespace-nowrap pl-2 text-xs ${
        active ? "bg-slate-800 text-slate-100" : "bg-slate-900 text-slate-500"
      }`}
      style={markTint(color)}
      // The press must not take the keyboard away from the terminal.
      onMouseDown={(e) => e.preventDefault()}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }}
    >
      <span className={`absolute inset-x-0 top-0 h-0.5 ${active ? "bg-sky-500" : ""}`} />
      <span className={`h-2 w-2 shrink-0 rounded-full ${dot}`} />
      <span className={`truncate ${active ? "font-semibold" : ""}`} style={markText(color)}>
        {title}
      </span>
      {address && address !== title && <span className="min-w-0 truncate text-slate-500">{address}</span>}
      <span className="ml-auto flex shrink-0 origin-right scale-[0.8]">
        <IconButton icon={direction === "row" ? "splitColumn" : "splitRow"} label={t(direction === "row" ? "split.to_column" : "split.to_row")} onClick={onTurn} />
        <IconButton icon="close" label={t("split.hide_pane")} onClick={onClose} />
      </span>
    </div>
  );
}
