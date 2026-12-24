import { useEffect, useState } from "react";
import { api, errorText, type PasswordSource } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import Movable from "./Movable";

/** Always as long as this, so that the dots do not tell the length. */
const DOTS = "•".repeat(12);

/** Seconds before the dialog closes itself (and forgets the password). */
const AUTO_CLOSE = 15;

interface Props {
  nodeId: string;
  nodeName: string;
  password: string;
  source: PasswordSource;
  onClose: () => void;
}

/** Gives a connection's password to copy, and shows it when asked; closes after 15 s. */
export default function PasswordReveal({ nodeId, nodeName, password, source, onClose }: Props) {
  const [left, setLeft] = useState(AUTO_CLOSE);
  const [shown, setShown] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  useEffect(() => {
    const timer = window.setInterval(() => setLeft((s) => s - 1), 1000);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => {
    if (left <= 0) onClose();
  }, [left, onClose]);
  useLayer(ESC.dialog, onClose);

  const own = source.kind === "own";
  const from =
    source.kind === "folder"
      ? t("reveal.from_folder", { name: source.name })
      : source.kind === "domain"
        ? t("reveal.from_domain", { name: source.name })
        : source.kind === "device"
          ? t("reveal.from_device", { name: source.name })
          : source.kind === "shared"
            ? t("reveal.from_shared", { name: source.name })
        : t(own ? "reveal.own" : "reveal.from_defaults");

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50" onMouseDown={onClose}>
      <Movable
        className="w-96 rounded-lg border border-slate-700 bg-slate-900 p-4 shadow-xl"
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-label={t("menu.show_password")}
      >
        <div className="mb-2 flex items-center">
          <h2 className="mr-auto truncate text-sm font-semibold text-slate-200">🔑 {nodeName}</h2>
          <span className="text-xs text-slate-500">{t("reveal.seconds", { n: left })}</span>
        </div>
        <div className="mb-1 flex items-start rounded border border-slate-700 bg-slate-950 font-mono text-sm text-slate-100">
          {shown ? (
            <span data-password className="min-w-0 flex-1 select-all break-all px-3 py-2">{password}</span>
          ) : (
            <span data-password className="min-w-0 flex-1 select-none px-3 py-2 tracking-widest text-slate-400" aria-label={t("reveal.hidden")}>{DOTS}</span>
          )}
          <button
            type="button"
            className="m-1 shrink-0 rounded p-1.5 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
            title={t(shown ? "reveal.hide" : "reveal.show")}
            aria-label={t(shown ? "reveal.hide" : "reveal.show")}
            onClick={() => {
              setShown(!shown);
              // Time to read it, counted from now.
              if (!shown) setLeft(AUTO_CLOSE);
            }}
          >
            <svg viewBox="0 0 24 24" className="h-4 w-4" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
              <circle cx="12" cy="12" r="3" />
              {shown && <path d="M4 4l16 16" />}
            </svg>
          </button>
        </div>
        <p className={`mb-3 text-xs ${own ? "text-slate-400" : "italic text-sky-400"}`}>{from}</p>
        {note && <p className="mb-2 text-xs text-emerald-400">{note}</p>}
        <div className="flex justify-end gap-2">
          <button
            className="rounded bg-sky-600 px-3 py-1 text-sm text-white hover:bg-sky-500"
            onClick={() =>
              api
                .copyNodePassword(nodeId)
                .then(() => setNote(t("reveal.copied")))
                .catch((err) => setNote(errorText(err)))
            }
          >
            {t("common.copy")}
          </button>
          <button className="rounded border border-slate-700 px-3 py-1 text-sm text-slate-300 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
