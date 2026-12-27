import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { KINDS, MAX_LENGTH, MIN_LENGTH } from "../password";
import { newPassword, usePassword } from "../passwordStore";
import CopyButton from "./CopyButton";
import Movable from "./Movable";

/** Password generator; used in the Tools panel and in a dialog. */
export function PasswordGeneratorForm() {
  const { options, password } = usePassword();
  const chosen = KINDS.filter((kind) => options[kind]);
  return (
    <div className="space-y-2">
      <p data-generated className="select-all break-all rounded-md border border-slate-700 bg-slate-950 px-2.5 py-2 font-mono text-slate-100">
        {password}
      </p>
      <div className="flex gap-2">
        <CopyButton key={password} text={password} secret label={t("common.copy")} className="flex-1 justify-center rounded-md bg-sky-600 px-3 py-1 text-white hover:bg-sky-500" />
        <button type="button" className="flex-1 rounded-md border border-slate-700 px-3 py-1 hover:bg-slate-800" onClick={() => newPassword()}>
          {t("generator.new")}
        </button>
      </div>
      <label className="flex items-center gap-2 text-xs text-slate-400">
        {t("generator.length")}
        <input type="range" className="min-w-0 flex-1" min={MIN_LENGTH} max={MAX_LENGTH} value={options.length} onChange={(e) => newPassword({ length: Number(e.target.value) })} />
        <span className="w-5 text-right tabular-nums text-slate-200">{options.length}</span>
      </label>
      <div className="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
        {KINDS.map((kind) => (
          <label key={kind} className="flex items-center gap-2">
            {/* One kind always stays. */}
            <input type="checkbox" checked={options[kind]} disabled={options[kind] && chosen.length === 1} onChange={(e) => newPassword({ [kind]: e.target.checked })} />
            {t(`generator.${kind}`)}
          </label>
        ))}
      </div>
      <label className="flex items-center gap-2 text-xs">
        <input type="checkbox" checked={options.clear} onChange={(e) => newPassword({ clear: e.target.checked })} />
        {t("generator.clear")}
      </label>
      <p className="text-xs text-slate-500">{t("generator.hint")}</p>
    </div>
  );
}

export default function PasswordGeneratorDialog({ onClose }: { onClose: () => void }) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable role="dialog" aria-label={t("generator.title")} onMouseDown={(e) => e.stopPropagation()} className="w-96 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <div className="mb-3 flex items-center gap-2">
          <h2 className="min-w-0 flex-1 truncate font-semibold">{t("generator.title")}</h2>
          <button type="button" className="rounded px-1.5 text-slate-400 hover:bg-slate-800" title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        </div>
        <PasswordGeneratorForm />
      </Movable>
    </div>
  );
}
