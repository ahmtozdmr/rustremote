import { useState } from "react";
import { api, errorText, type VaultStatus } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import Movable from "./Movable";

/** Asked once; after that it is under Settings > Security. */
const ASKED = "rustremote.encrypt_hosts.asked";

/** A vault of a version up to 0.3.5, whose host names are readable in the file. */
export const isOldVault = (status: VaultStatus) => status.unlocked && !status.passwordless && !status.hostsEncrypted;
export const wasAsked = () => localStorage.getItem(ASKED) === "1";

interface Props {
  onBackup: () => void;
  onDone: (status: VaultStatus) => void;
  onLater: () => void;
}

/** Older versions cannot open the vault afterwards, so nobody is converted unasked. */
export default function EncryptHosts({ onBackup, onDone, onLater }: Props) {
  useLang();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function later() {
    if (busy) return;
    localStorage.setItem(ASKED, "1");
    onLater();
  }
  useLayer(ESC.dialog, later);

  async function encrypt() {
    setBusy(true);
    setError(null);
    try {
      onDone(await api.vaultEncryptHosts());
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  const plain = "rounded-md border border-slate-700 px-3 py-1.5 text-slate-300 hover:bg-slate-800 disabled:opacity-50";
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("encrypt_hosts.title")} data-encrypt-hosts className="flex w-[32rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">{t("encrypt_hosts.title")}</h2>
        <p className="text-slate-300">{t("encrypt_hosts.info")}</p>
        <p className="text-amber-400">{t("encrypt_hosts.warning")}</p>
        {error && <p role="alert" className="text-red-400">{error}</p>}
        <div className="mt-1 flex gap-2">
          <button type="button" className={plain} disabled={busy} onClick={onBackup}>
            {t("encrypt_hosts.backup")}
          </button>
          <button type="button" className={`${plain} ml-auto`} disabled={busy} onClick={later}>
            {t("encrypt_hosts.later")}
          </button>
          <button type="button" autoFocus className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50" disabled={busy} onClick={() => void encrypt()}>
            {t("encrypt_hosts.now")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
