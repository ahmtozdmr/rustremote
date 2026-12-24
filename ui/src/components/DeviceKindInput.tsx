import type { Inh } from "../api";
import { DEVICE_KINDS } from "../commands";
import { kindInfo, OTHER_KIND } from "../deviceKind";
import { t } from "../i18n";
import { CATEGORIES } from "../packs";
import { input } from "./nodeFields";

/** Makers and products keep their names in every language. */
export const kindTitle = (id: string): string => kindInfo(id)?.title ?? (id === OTHER_KIND ? t("kind.other") : id);

interface Props {
  value: Inh<string | null>;
  /** What the folders above say; without this property the value cannot be inherited. */
  inherited?: string | null;
  autoFocus?: boolean;
  onChange: (value: Inh<string | null>) => void;
}

/** One list for every device type, by category. */
export function DeviceKindInput({ value, inherited, autoFocus, onChange }: Props) {
  const own = value === "inherit" ? null : value.value;
  // Nothing set above: inheriting and "by itself" are the same.
  const inherits = inherited !== undefined && inherited !== null;
  return (
    <select
      autoFocus={autoFocus}
      className={input}
      aria-label={t("kind.label")}
      value={value === "inherit" ? (inherits ? "inherit" : "") : (own ?? "")}
      onChange={(e) => onChange(e.target.value === "inherit" ? "inherit" : e.target.value === "" ? (inherited === undefined || inherits ? { value: null } : "inherit") : { value: e.target.value })}
    >
      {inherits && <option value="inherit">{t("kind.inherit", { kind: kindTitle(inherited) })}</option>}
      <option value="">{t("kind.auto")}</option>
      {CATEGORIES.map((category) => (
        <optgroup key={category} label={t(`pack.${category}`)}>
          {DEVICE_KINDS.filter((k) => k.category === category).map((k) => (
            <option key={k.id} value={k.id}>
              {k.models ? `${k.title} (${k.models})` : k.title}
            </option>
          ))}
        </optgroup>
      ))}
      <option value={OTHER_KIND}>{t("kind.other")}</option>
      {own && own !== OTHER_KIND && !kindInfo(own) && <option value={own}>{own}</option>}
    </select>
  );
}
