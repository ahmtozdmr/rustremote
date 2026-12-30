import type { AppError } from "../api";
import { t } from "../i18n";
import Movable from "./Movable";

/** Errors that a server's identity is unknown or has changed. */
const TEXTS = {
  host_key_unknown: { title: "hostkey.new_title", text: "hostkey.new_text", accept: "hostkey.trust", changed: false },
  host_key_changed: { title: "hostkey.changed_title", text: "hostkey.changed_text", accept: "hostkey.accept_new", changed: true },
  rdp_certificate_unknown: { title: "rdpcert.new_title", text: "rdpcert.new_text", accept: "hostkey.trust", changed: false },
  rdp_certificate_changed: { title: "rdpcert.changed_title", text: "rdpcert.changed_text", accept: "rdpcert.accept_new", changed: true },
} as const;

export function asksForTrust(code: string): code is keyof typeof TEXTS {
  return code in TEXTS;
}

interface Props {
  error: AppError;
  /** What server it is, if not the one of the tab. */
  note?: string;
  /** Why saving the answer failed. */
  problem?: string | null;
  onTrust: () => void;
  onCancel: () => void;
}

/** Shows the fingerprint of a server that is new or has changed and asks whether to trust it. */
export default function ServerIdentityPrompt({ error, note, problem, onTrust, onCancel }: Props) {
  if (!asksForTrust(error.code)) return null;
  const { title, text, accept, changed } = TEXTS[error.code];
  return (
    <div className="absolute inset-0 z-20 flex items-center justify-center bg-black/60">
      <Movable
        role="alertdialog"
        aria-label={t(title)}
        className={`w-[30rem] max-w-[90%] space-y-3 rounded-xl border p-6 text-sm ${changed ? "border-red-600 bg-red-950" : "border-slate-700 bg-slate-900"}`}
      >
        <h2 className={`text-base font-semibold ${changed ? "text-red-300" : ""}`}>{changed ? `⚠ ${t(title)}` : t(title)}</h2>
        {note && <p className="font-medium text-slate-200">{note}</p>}
        <p className="text-slate-300">{t(text, { addr: `${error.host}:${error.port}` })}</p>
        <code className="block select-text break-all rounded bg-black/40 p-2 text-xs text-sky-300">{error.fingerprint}</code>
        {problem && <p className="text-red-300">{problem}</p>}
        <div className="flex justify-end gap-2 pt-1">
          <button className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onCancel}>
            {t("common.cancel")}
          </button>
          <button className={`rounded-md px-4 py-1.5 font-medium text-white ${changed ? "bg-red-700 hover:bg-red-600" : "bg-sky-600 hover:bg-sky-500"}`} onClick={onTrust}>
            {t(accept)}
          </button>
        </div>
      </Movable>
    </div>
  );
}
