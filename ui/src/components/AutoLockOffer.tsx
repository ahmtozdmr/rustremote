import { useEffect } from "react";
import { t, useLang } from "../i18n";
import { NEW_VAULT_AUTO_LOCK } from "../lockState";

const ASKED = "rustremote.auto_lock.asked";
export const autoLockAsked = () => localStorage.getItem(ASKED) === "1";

/** Offered once to somebody whose vault never locks itself; after that it is under Settings > Security. */
export default function AutoLockOffer({ onTurnOn, onClose }: { onTurnOn: () => void; onClose: () => void }) {
  useLang();
  useEffect(() => localStorage.setItem(ASKED, "1"), []);
  return (
    <div className="flex items-center gap-3 bg-sky-950 px-3 py-1.5 text-sm text-sky-200" data-auto-lock-offer>
      <span>{t("autolock.offer", { n: NEW_VAULT_AUTO_LOCK })}</span>
      <button
        className="mr-auto shrink-0 rounded border border-sky-700 px-2 py-0.5 text-xs hover:bg-sky-900"
        onClick={() => {
          onTurnOn();
          onClose();
        }}
      >
        {t("autolock.turn_on")}
      </button>
      <button title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>×</button>
    </div>
  );
}
