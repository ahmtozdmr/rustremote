import { useState } from "react";
import { api, errorText, type UpdateInfo } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { working, type StorePhase } from "../storeUpdate";

interface Props {
  update: UpdateInfo;
  phase: StorePhase;
  /** Open tabs, which the installation closes. */
  sessions: number;
  /** Start the next step: the download, then the installation. */
  onStart: () => void;
  onDismissed: () => void;
  onClose: () => void;
}

/** Update from the Microsoft Store: download while working, then install, which closes the app. */
export default function StoreUpdateDialog({ update, phase, sessions, onStart, onDismissed, onClose }: Props) {
  useLang();
  useLayer(ESC.dialog, onClose);
  const [error, setError] = useState<string | null>(null);
  const problem = "problem" in phase ? phase.problem : undefined;
  const percent = phase.step === "downloading" ? Math.round(phase.share * 100) : 0;

  async function attempt(action: () => Promise<void>) {
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <div role="dialog" aria-label={t("update.title")} className="flex w-[30rem] max-w-[95vw] flex-col rounded-xl border border-slate-700 bg-slate-900 text-sm shadow-xl">
        <header className="border-b border-slate-800 px-5 py-4">
          <h2 className="text-base font-semibold">{t("update.title")}</h2>
          <p className="mt-1 text-slate-400">
            <span className="tabular-nums">v{update.currentVersion}</span>
            {update.latestVersion && (
              <>
                {" → "}
                <span className="font-semibold tabular-nums text-sky-400">v{update.latestVersion}</span>
              </>
            )}
            <span className="text-slate-500"> · Microsoft Store</span>
          </p>
        </header>
        <div className="space-y-3 px-5 py-4 text-slate-300" aria-live="polite">
          {phase.step === "offered" && <p>{t("update.store_offer")}</p>}
          {phase.step === "downloading" && (
            <>
              <p>{t("update.store_downloading")}</p>
              <div className="flex items-center gap-3">
                <div role="progressbar" aria-label={t("update.store_download")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} className="h-1.5 flex-1 overflow-hidden rounded bg-slate-800">
                  <div className="h-full bg-sky-500" style={{ width: `${percent}%` }} />
                </div>
                <span className="w-10 text-right text-xs tabular-nums text-slate-400">{percent}%</span>
              </div>
            </>
          )}
          {phase.step === "ready" && (
            <>
              <p>{t("update.store_ready")}</p>
              {sessions > 0 && <p className="text-amber-400">{t("update.store_sessions", { n: sessions })}</p>}
            </>
          )}
          {phase.step === "installing" && <p>{t("update.store_installing")}</p>}
          {phase.step === "installed" && <p>{t("update.store_installed")}</p>}
          {problem && <p className="text-amber-400">{t(`update.store_${problem}`)}</p>}
          <button type="button" className="text-xs text-sky-400 hover:underline" onClick={() => void attempt(api.storeUpdatePage)}>
            {t("update.store_page")}
          </button>
          {error && <p className="text-xs text-red-400">{error}</p>}
        </div>
        <footer className="flex items-center gap-2 border-t border-slate-800 px-5 py-3">
          {phase.step === "offered" && update.latestVersion && (
            <button
              type="button"
              className="rounded-md px-3 py-1.5 text-slate-400 hover:bg-slate-800"
              onClick={() =>
                void attempt(async () => {
                  await api.dismissUpdate(update.latestVersion ?? "");
                  onDismissed();
                  onClose();
                })
              }
            >
              {t("update.skip")}
            </button>
          )}
          <button type="button" className="ml-auto rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t(phase.step === "installed" ? "common.close" : "update.store_later")}
          </button>
          {phase.step !== "installed" && (
            <button type="button" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50" disabled={working(phase)} onClick={onStart}>
              {t(phase.step === "ready" || phase.step === "installing" ? "update.store_install" : "update.store_download")}
            </button>
          )}
        </footer>
      </div>
    </div>
  );
}
