import { t } from "../i18n";
import type { Scope, Scopes } from "../siteScope";
import { input } from "./nodeFields";

const CHOOSE = "?";

/** Whose devices are asked: a folder around the host, another one, or the whole list. */
export default function ScopeSelect({ scopes, value, onChange }: { scopes: Scopes; value: Scope; onChange: (scope: string | null) => void }) {
  const option = ({ id, label, count }: { id: string; label: string; count: number }) => (
    <option key={id} value={id}>
      {t("scope.folder", { name: label, n: count })}
    </option>
  );
  return (
    <label className="flex shrink-0 items-center gap-2 text-xs text-slate-400" data-scope>
      <span className="shrink-0">{t("scope.label")}</span>
      <select className={`${input} min-w-0 text-xs`} style={{ paddingBlock: "0.25rem" }} value={value === undefined ? CHOOSE : (value ?? "")} onChange={(e) => onChange(e.target.value || null)}>
        {value === undefined && (
          <option value={CHOOSE} disabled>
            {t("scope.choose")}
          </option>
        )}
        {scopes.around.length > 0 && <optgroup label={t("scope.around")}>{scopes.around.map(option)}</optgroup>}
        <option value="">{t("scope.all", { n: scopes.all })}</option>
        {scopes.others.length > 0 && <optgroup label={t("scope.others")}>{scopes.others.map(option)}</optgroup>}
      </select>
    </label>
  );
}
