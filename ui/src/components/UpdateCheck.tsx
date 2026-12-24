import { useEffect, useRef, useState } from "react";
import { api, errorText, type UpdateCheckResult, type UpdateInfo } from "../api";
import { t } from "../i18n";

type State = "idle" | "checking" | UpdateCheckResult | { status: "failed"; message: string };

/** "Check for updates" button with its result next to it (Settings > About). */
export default function UpdateCheck({ onUpdate }: { onUpdate: (update: UpdateInfo) => void }) {
  const [state, setState] = useState<State>("idle");
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  async function check() {
    setState("checking");
    try {
      const result = await api.checkForUpdates(true);
      if (!mounted.current) return;
      setState(result);
      if (result.status === "update_available") onUpdate(result.update);
    } catch (err) {
      if (mounted.current) setState({ status: "failed", message: errorText(err) });
    }
  }

  return (
    <div className="mt-2 flex flex-wrap items-center gap-3 text-xs" aria-live="polite">
      <button type="button" className="rounded-md border border-slate-700 px-2.5 py-1 hover:bg-slate-800 disabled:opacity-50" disabled={state === "checking"} onClick={() => void check()}>
        {t("update.check")}
      </button>
      {state === "checking" && <span className="text-slate-400">{t("update.checking")}</span>}
      {typeof state === "object" && state.status === "up_to_date" && <span className="text-emerald-400">{t("update.up_to_date")}</span>}
      {typeof state === "object" && state.status === "update_available" && (
        <button type="button" className="text-sky-400 hover:underline" onClick={() => onUpdate(state.update)}>
          {state.update.latestVersion ? t("update.available", { version: state.update.latestVersion }) : t("update.available_unknown")}
        </button>
      )}
      {typeof state === "object" && state.status === "error" && <span className="text-amber-400">{t(`update.error_${state.reason}`)}</span>}
      {typeof state === "object" && state.status === "failed" && <span className="text-red-400">{state.message}</span>}
    </div>
  );
}
