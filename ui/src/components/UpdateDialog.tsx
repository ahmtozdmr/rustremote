import { useState } from "react";
import { api, errorText, type UpdateInfo } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { getLang, t, useLang } from "../i18n";
import { parseNotes } from "../releaseNotes";
import { working, type StorePhase } from "../storeUpdate";
import { formatSize } from "../transferRate";
import Movable from "./Movable";
import UpdateProgress from "./UpdateProgress";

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

function releaseDate(iso: string | null): string | null {
  const date = iso ? new Date(iso) : null;
  if (!date || Number.isNaN(date.getTime())) return null;
  return date.toLocaleDateString(getLang(), { year: "numeric", month: "long", day: "numeric" });
}

/** What is new in the latest release. The app installs it by itself, or shows where to get it. */
export default function UpdateDialog({ update, phase, sessions, onStart, onDismissed, onClose }: Props) {
  useLang();
  useLayer(ESC.dialog, onClose);
  const [error, setError] = useState<string | null>(null);
  const inApp = update.inApp === "ready";
  const problem = "problem" in phase ? phase.problem : undefined;
  const notes = parseNotes(update.notes);
  const date = releaseDate(update.publishedAt);

  async function open(url: string) {
    setError(null);
    try {
      await api.openProjectLink(url);
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function skip() {
    try {
      await api.dismissUpdate(update.latestVersion ?? "");
      onDismissed();
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("update.title")} className="flex max-h-[80vh] w-[34rem] max-w-[95vw] flex-col rounded-xl border border-slate-700 bg-slate-900 text-sm shadow-xl">
        <header data-title className="border-b border-slate-800 px-5 py-4">
          <h2 className="text-base font-semibold">{t("update.title")}</h2>
          <p className="mt-1 text-slate-400">
            <span className="tabular-nums">v{update.currentVersion}</span>
            {" → "}
            <span className="font-semibold tabular-nums text-sky-400">v{update.latestVersion}</span>
            {update.beta && <span className="ml-2 rounded border border-amber-500/60 px-1.5 text-xs text-amber-400">{t("update.beta")}</span>}
            {date && <span className="text-slate-500"> · {date}</span>}
          </p>
          {update.beta && <p className="mt-1 text-xs text-amber-400">{t("update.beta_note")}</p>}
        </header>
        <div className="min-h-0 flex-1 select-text space-y-1 overflow-y-auto px-5 py-4">
          <div className="mb-2 flex items-baseline gap-3">
            <h3 className="text-xs font-semibold uppercase tracking-wide text-slate-300">{t("update.notes")}</h3>
            <button type="button" className="ml-auto text-xs text-sky-400 hover:underline" onClick={() => void open(update.releaseUrl)}>
              {t("update.on_github")}
            </button>
          </div>
          {notes.length === 0 && <p className="text-slate-500">{t("update.no_notes")}</p>}
          {notes.map(({ kind, text }, i) =>
            kind === "heading" ? (
              <h4 key={i} className="pb-0.5 pt-3 text-[0.9375rem] font-semibold text-slate-100">
                {text}
              </h4>
            ) : (
              <p key={i} className={`break-words leading-relaxed text-slate-300 ${kind === "item" ? "ml-5 list-item list-disc pl-1 marker:text-slate-500" : ""}`}>
                {text}
              </p>
            ),
          )}
        </div>
        {inApp ? (
          <div className="space-y-2 border-t border-slate-800 px-5 py-3 text-slate-300" aria-live="polite">
            {phase.step === "offered" && <p>{t("update.app_offer")}</p>}
            {phase.step === "downloading" && (
              <>
                <p>{t("update.store_downloading")}</p>
                <UpdateProgress share={phase.share} label={t("update.store_download")} />
              </>
            )}
            {phase.step === "ready" && (
              <>
                <p>{t("update.app_ready")}</p>
                {sessions > 0 && <p className="text-amber-400">{t("update.store_sessions", { n: sessions })}</p>}
              </>
            )}
            {phase.step === "installing" && <p>{t("update.store_installing")}</p>}
            {phase.step === "installed" && <p>{t("update.store_installed")}</p>}
            {problem && <p className="text-amber-400">{t(`update.app_${problem}`)}</p>}
            <button type="button" className="text-xs text-sky-400 hover:underline" onClick={() => void open(update.releaseUrl)}>
              {t("update.open_page")}
            </button>
          </div>
        ) : (
          update.packages.length > 0 && (
            <div className="border-t border-slate-800 px-5 py-3">
              {update.inApp !== "manual" && <p className="mb-2 text-xs text-amber-400">{t(update.inApp === "read_only" ? "update.app_read_only" : "update.app_network_folder")}</p>}
              <p className="mb-1 text-xs text-slate-500">{t(update.portable ? "update.package_portable" : "update.package_installer")}</p>
              {update.packages.map((p) => (
                <button key={p.url} type="button" className="flex w-full items-baseline gap-2 py-0.5 text-left text-xs text-sky-400 hover:underline" onClick={() => void open(p.url)}>
                  <span className="min-w-0 truncate">{p.name}</span>
                  <span className="shrink-0 text-slate-500">{formatSize(p.size)}</span>
                </button>
              ))}
            </div>
          )
        )}
        {error && <p className="px-5 pb-2 text-xs text-red-400">{error}</p>}
        <footer className="flex items-center gap-2 border-t border-slate-800 px-5 py-3">
          {(!inApp || phase.step === "offered") && (
            <button type="button" className="rounded-md px-3 py-1.5 text-slate-400 hover:bg-slate-800" onClick={() => void skip()}>
              {t("update.skip")}
            </button>
          )}
          <button type="button" className="ml-auto rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t(inApp && phase.step !== "installed" ? "update.store_later" : "common.close")}
          </button>
          {!inApp && (
            <button type="button" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500" onClick={() => void open(update.releaseUrl)}>
              {t("update.open_page")}
            </button>
          )}
          {inApp && phase.step !== "installed" && (
            <button type="button" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50" disabled={working(phase)} onClick={onStart}>
              {t(phase.step === "ready" || phase.step === "installing" ? "update.store_install" : "update.store_download")}
            </button>
          )}
        </footer>
      </Movable>
    </div>
  );
}
