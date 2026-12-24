import { DEVICE_KINDS } from "../commands";
import { t } from "../i18n";
import { CATEGORIES, packIsOn, withCategory, withPack, type PackChoices } from "../packs";

const small = "rounded px-1.5 py-0.5 text-xs text-slate-400 hover:bg-slate-700 hover:text-slate-200 disabled:pointer-events-none disabled:opacity-40";

/** Device types whose ready-made commands are offered: in Settings and in the command vault. */
export default function PackSwitches({ choices, onChange }: { choices: PackChoices; onChange: (next: PackChoices) => void }) {
  return (
    <div className="space-y-3">
      {CATEGORIES.map((category) => {
        const kinds = DEVICE_KINDS.filter((k) => k.category === category);
        const on = kinds.filter((k) => packIsOn(choices, k)).length;
        return (
          <fieldset key={category} data-category={category} className="rounded-md border border-slate-800">
            <legend className="sr-only">{t(`pack.${category}`)}</legend>
            <div className="flex flex-wrap items-center gap-x-1.5 border-b border-slate-800 px-2 py-1">
              <span className="font-medium">{t(`pack.${category}`)}</span>
              <span className="text-xs tabular-nums text-slate-500">{t("pack.count", { on, all: kinds.length })}</span>
              <span className="ml-auto whitespace-nowrap">
                <button type="button" className={small} disabled={on === kinds.length} onClick={() => onChange(withCategory(choices, category, true))}>
                  {t("pack.all_on")}
                </button>
                <button type="button" className={small} disabled={on === 0} onClick={() => onChange(withCategory(choices, category, false))}>
                  {t("pack.all_off")}
                </button>
              </span>
            </div>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(13rem,1fr))] gap-x-3 p-1.5">
              {kinds.map((k) => (
                <label key={k.id} className="flex cursor-pointer items-start gap-2 rounded px-1 py-1 hover:bg-slate-800/60">
                  <input type="checkbox" name={`pack-${k.id}`} className="mt-0.5 accent-sky-500" checked={packIsOn(choices, k)} onChange={(e) => onChange(withPack(choices, k.id, e.target.checked))} />
                  <span className="min-w-0">
                    {k.title}
                    {k.models && <span className="block text-[11px] text-slate-500">{k.models}</span>}
                  </span>
                </label>
              ))}
            </div>
          </fieldset>
        );
      })}
      <button type="button" className={small} disabled={Object.keys(choices).length === 0} onClick={() => onChange({})}>
        {t("pack.reset")}
      </button>
    </div>
  );
}
