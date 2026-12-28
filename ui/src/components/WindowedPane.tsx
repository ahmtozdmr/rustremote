import { useEffect } from "react";
import { api } from "../api";
import { ChromeIcon } from "../chromeIcons";
import { t } from "../i18n";
import { windowTitle, type WindowTab } from "../tabWindows";

interface Props {
  tabKey: string;
  /** What the window has to show. */
  tab: WindowTab;
  onBack: () => void;
}

/** Takes the place of a terminal that is in its own window, and keeps that window up to date. */
export default function WindowedPane({ tabKey, tab, onBack }: Props) {
  const text = JSON.stringify(tab);
  useEffect(() => {
    const now = JSON.parse(text) as WindowTab;
    void api.tabWindowUpdate(tabKey, now.locked ? "RustRemote" : windowTitle(now.title), now).catch(() => undefined);
  }, [tabKey, text]);
  return (
    <div className="flex h-full flex-col items-center justify-center gap-4 p-6 text-center text-slate-500">
      <ChromeIcon name="window" size={36} />
      <p className="text-sm">{t("window.elsewhere", { title: tab.title })}</p>
      <div className="flex flex-wrap justify-center gap-2 text-sm">
        <button type="button" className="rounded-md border border-slate-700 px-3 py-1.5 text-slate-300 hover:border-sky-600 hover:bg-slate-900" onClick={() => void api.tabWindowFocus(tabKey)}>
          {t("window.to_front")}
        </button>
        <button type="button" className="rounded-md border border-slate-700 px-3 py-1.5 text-slate-300 hover:border-sky-600 hover:bg-slate-900" onClick={onBack}>
          {t("window.back")}
        </button>
      </div>
    </div>
  );
}
