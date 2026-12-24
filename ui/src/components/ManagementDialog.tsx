import { useState, type FormEvent } from "react";
import { errorText } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import Movable from "./Movable";

/** Asks for the address of a management page that is not in the list. `onSave` throws when it cannot be used. */
export default function ManagementDialog({ name, value, onSave, onClose }: { name: string; value: string; onSave: (address: string) => Promise<void>; onClose: () => void }) {
  useLayer(ESC.dialog, onClose);
  const [address, setAddress] = useState(value);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!address.trim()) return;
    try {
      await onSave(address.trim());
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable as="form" role="dialog" aria-label={t("management.menu")} onMouseDown={(e) => e.stopPropagation()} onSubmit={submit} className="w-96 space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="font-semibold">
          {t("management.menu")}
          <span className="block truncate text-xs font-normal text-slate-500">{name}</span>
        </h2>
        <input
          autoFocus
          autoComplete="off"
          spellCheck={false}
          aria-label={t("management.address")}
          placeholder=":8443/admin"
          className="w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500"
          value={address}
          onFocus={(e) => e.target.select()}
          onChange={(e) => {
            setAddress(e.target.value);
            setError(null);
          }}
        />
        <p className="text-xs text-slate-500">{t("management.address_hint")}</p>
        {error && <p className="text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button type="submit" disabled={!address.trim()} className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50">
            {t("management.open_button")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
