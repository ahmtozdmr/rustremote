import { useEffect, useState } from "react";
import { api, errorText, type PasswordSource } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import Movable from "./Movable";

/** Seconds before the dialog closes itself (and forgets the password). */
const AUTO_CLOSE = 15;

interface Props {
  nodeId: string;
  nodeName: string;
  password: string;
  source: PasswordSource;
  onClose: () => void;
}

/** Briefly shows a connection's password; closes after 15 s. */
export default function PasswordReveal({ nodeId, nodeName, password, source, onClose }: Props) {
  const [left, setLeft] = useState(AUTO_CLOSE);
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
        <div className="mb-1 select-all break-all rounded border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100">
          {password}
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
