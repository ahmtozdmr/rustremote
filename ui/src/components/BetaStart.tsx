import type { BetaNotice } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import Movable from "./Movable";

interface Props {
  notice: BetaNotice;
  /** Save a backup by hand. */
  onBackup: () => void;
  onClose: () => void;
}

/** First start of a beta: where the copy of the vault is, and what it is for. */
export default function BetaStart({ notice, onBackup, onClose }: Props) {
  useLang();
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("beta.title", { version: notice.version })} data-beta-start className="flex w-[32rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 data-title className="text-base font-semibold">{t("beta.title", { version: notice.version })}</h2>
        <p className="text-slate-300">{t("beta.info")}</p>
        {notice.copy ? (
          <>
            <p className="text-slate-300">{t("beta.copied")}</p>
            <p className="select-all break-all rounded-md border border-slate-800 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-300">{notice.copy}</p>
            <p className="text-xs text-slate-500">{t("beta.go_back")}</p>
          </>
        ) : (
          <p role="alert" className="text-amber-400">{t("beta.copy_failed")}</p>
        )}
        <div className="mt-1 flex justify-end gap-2">
          {!notice.copy && (
            <button type="button" className="rounded-md border border-slate-700 px-3 py-1.5 text-slate-300 hover:bg-slate-800" onClick={onBackup}>
              {t("encrypt_hosts.backup")}
            </button>
          )}
          <button type="button" autoFocus className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
