import { useState } from "react";
import { api, errorText, type UpdateInfo } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { getLang, t, useLang } from "../i18n";
import { parseNotes } from "../releaseNotes";
import { formatSize } from "../transferRate";

interface Props {
  update: UpdateInfo;
  onDismissed: (version: string) => void;
  onClose: () => void;
}

function releaseDate(iso: string | null): string | null {
  const date = iso ? new Date(iso) : null;
  if (!date || Number.isNaN(date.getTime())) return null;
  return date.toLocaleDateString(getLang(), { year: "numeric", month: "long", day: "numeric" });
}

/** What is new in the latest release and where to get it. Nothing is downloaded here. */
export default function UpdateDialog({ update, onDismissed, onClose }: Props) {
  useLang();
  useLayer(ESC.dialog, onClose);
  const [error, setError] = useState<string | null>(null);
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
      await api.dismissUpdate(update.latestVersion);
      onDismissed(update.latestVersion);
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <div role="dialog" aria-label={t("update.title")} className="flex max-h-[80vh] w-[34rem] max-w-[95vw] flex-col rounded-xl border border-slate-700 bg-slate-900 text-sm shadow-xl">
        <header className="border-b border-slate-800 px-5 py-4">
          <h2 className="text-base font-semibold">{t("update.title")}</h2>
          <p className="mt-1 text-slate-400">
            <span className="tabular-nums">v{update.currentVersion}</span>
            {" → "}
            <span className="font-semibold tabular-nums text-sky-400">v{update.latestVersion}</span>
            {date && <span className="text-slate-500"> · {date}</span>}
          </p>
        </header>
        <div className="min-h-0 flex-1 select-text space-y-1 overflow-y-auto px-5 py-4">
          <div className="mb-2 flex items-baseline gap-3">
            <h3 className="text-xs font-semibold uppercase tracking-wide text-slate-500">{t("update.notes")}</h3>
            <button type="button" className="ml-auto text-xs text-sky-400 hover:underline" onClick={() => void open(update.releaseUrl)}>
              {t("update.on_github")}
            </button>
          </div>
          {notes.length === 0 && <p className="text-slate-500">{t("update.no_notes")}</p>}
          {notes.map(({ kind, text }, i) =>
            kind === "heading" ? (
              <p key={i} className="pt-2 font-semibold text-slate-200">
                {text}
              </p>
            ) : (
              <p key={i} className={`break-words text-slate-300 ${kind === "item" ? "ml-4 list-item list-disc" : ""}`}>
                {text}
              </p>
            ),
          )}
        </div>
        {update.packages.length > 0 && (
          <div className="border-t border-slate-800 px-5 py-3">
            <p className="mb-1 text-xs text-slate-500">{t(update.portable ? "update.package_portable" : "update.package_installer")}</p>
            {update.packages.map((p) => (
              <button key={p.url} type="button" className="flex w-full items-baseline gap-2 py-0.5 text-left text-xs text-sky-400 hover:underline" onClick={() => void open(p.url)}>
                <span className="min-w-0 truncate">{p.name}</span>
                <span className="shrink-0 text-slate-500">{formatSize(p.size)}</span>
              </button>
            ))}
          </div>
        )}
        {error && <p className="px-5 pb-2 text-xs text-red-400">{error}</p>}
        <footer className="flex items-center gap-2 border-t border-slate-800 px-5 py-3">
          <button type="button" className="rounded-md px-3 py-1.5 text-slate-400 hover:bg-slate-800" onClick={() => void skip()}>
            {t("update.skip")}
          </button>
          <button type="button" className="ml-auto rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
          <button type="button" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500" onClick={() => void open(update.releaseUrl)}>
            {t("update.open_page")}
          </button>
        </footer>
      </div>
    </div>
  );
}
