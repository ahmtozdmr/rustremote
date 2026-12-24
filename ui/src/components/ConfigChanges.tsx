import { useEffect, useMemo, type ReactNode } from "react";
import type { Tree } from "../api";
import type { DeviceHistory } from "../configBackup";
import { changesByDay, daysAgo, isChosen } from "../configList";
import { configNewsSeen, useConfigList } from "../configListStore";
import { getLang, t } from "../i18n";
import { Frame, primary } from "./BulkCommand";
import { Counts, small } from "./deviceParts";

/** Days of changes in the list. */
const DAYS = 30;

const dayName = (day: Date, now: number) => {
  const ago = daysAgo(day, now);
  return ago === 0 ? t("daily.today") : ago === 1 ? t("daily.yesterday") : day.toLocaleDateString(getLang(), { weekday: "long", day: "numeric", month: "long" });
};
const clock = (secs: number) => new Date(secs * 1000).toLocaleTimeString(getLang(), { timeStyle: "short" });

/** What changed on which device, day by day. */
export default function ConfigChanges({ tabs, tree, devices, onShow, onFailed, onClose }: { tabs: ReactNode; tree: Tree; devices: DeviceHistory[]; onShow: (node: string, version: string) => void; onFailed: () => void; onClose: () => void }) {
  const list = useConfigList();
  const now = Date.now();
  const days = useMemo(() => changesByDay(devices, now, DAYS), [devices, new Date(now).toDateString()]); // eslint-disable-line react-hooks/exhaustive-deps
  // What is new is seen now; it goes from the status bar.
  const news = !!list && list.unseen.length > 0;
  useEffect(() => {
    if (news) void configNewsSeen().catch(() => undefined);
  }, [news]);
  const nodes = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const failed = list ? Object.entries(list.tried).filter(([id, tried]) => tried.problem && nodes.has(id) && isChosen(list.marks, nodes, id)).length : 0;
  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      footer={
        <>
          <p className="mr-auto text-xs text-slate-500">{t("config.changes_note", { n: DAYS })}</p>
          <button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>
        </>
      }
    >
      {tabs}
      {failed > 0 && (
        <p className="flex shrink-0 items-center gap-2 text-xs text-amber-300">
          {t("config.failed_too", { n: failed })}
          <button type="button" className={`${small} text-slate-300`} onClick={onFailed}>{t("config.show")}</button>
        </p>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-changes>
        {days.length === 0 && <p className="p-3 text-slate-500">{t("daily.no_changes", { n: DAYS })}</p>}
        {days.map(({ day, changes }) => (
          <section key={day.getTime()}>
            <h3 className="sticky top-0 border-b border-slate-800 bg-slate-900 px-3 py-1 font-semibold text-slate-300">{dayName(day, now)}</h3>
            <ul>
              {changes.map(({ device, version }) => (
                <li key={version.id} className="flex items-center gap-3 border-b border-slate-800/60 px-3 py-1.5 [content-visibility:auto]">
                  <span className="w-10 shrink-0 tabular-nums text-slate-500">{clock(version.takenAt)}</span>
                  <span className="w-48 shrink-0 truncate font-medium text-slate-200" title={device.name}>{device.name}</span>
                  <span className="w-32 shrink-0 truncate font-mono text-slate-500">{device.host}</span>
                  <span className="w-20 shrink-0"><Counts added={version.added ?? 0} removed={version.removed ?? 0} /></span>
                  <span className="min-w-0 flex-1 truncate font-mono text-slate-500" title={version.note ?? undefined}>{version.note}</span>
                  <button type="button" className={small} onClick={() => onShow(device.nodeId, version.id)}>{t("config.show_diff")}</button>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </Frame>
  );
}
