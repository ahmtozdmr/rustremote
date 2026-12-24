import { ChromeIcon, type ChromeIconName } from "../chromeIcons";
import { t } from "../i18n";

export interface RailItem {
  /** Also the end of the label's key. */
  id: "servers" | "tools" | "commands" | "logs" | "team" | "settings" | "lock";
  icon: ChromeIconName;
  /** Its place is on the screen; leave out for an action. */
  open?: boolean;
  disabled?: boolean;
  run: () => void;
}

interface Props {
  places: RailItem[];
  /** At the lower end. */
  actions: RailItem[];
}

/** Bar on the left edge with the main places of the app. */
export default function Rail({ places, actions }: Props) {
  const button = ({ id, icon, open, disabled, run }: RailItem) => (
    <button
      key={id}
      type="button"
      data-rail={id}
      aria-pressed={open}
      disabled={disabled}
      onClick={run}
      className={`flex h-[50px] w-[62px] flex-col items-center justify-center gap-1 rounded-lg text-[11px] disabled:opacity-40 ${
        open ? "bg-slate-800 text-slate-50" : "text-slate-400 enabled:hover:text-slate-200"
      }`}
    >
      <ChromeIcon name={icon} size={19} />
      <span className="max-w-full truncate">{t(`rail.${id}`)}</span>
    </button>
  );
  return (
    <nav aria-label={t("rail.label")} className="flex w-[68px] shrink-0 flex-col items-center gap-1 overflow-y-auto py-2">
      {places.map(button)}
      <div className="mt-auto" />
      {actions.map(button)}
    </nav>
  );
}
