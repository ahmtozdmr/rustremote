import { useState } from "react";
import { t, useLang } from "../i18n";
import { input } from "./settingsForm";

/** Monospace fonts offered by name; each value ends in a generic fallback. */
const FONTS: [string, string][] = [
  ["Cascadia Mono", "Cascadia Mono, Consolas, monospace"],
  ["Consolas", "Consolas, monospace"],
  ["JetBrains Mono", "JetBrains Mono, monospace"],
  ["Fira Code", "Fira Code, monospace"],
  ["MesloLGS NF", "MesloLGS NF, monospace"],
  ["DejaVu Sans Mono", "DejaVu Sans Mono, monospace"],
  ["Courier New", "Courier New, monospace"],
];
const SYSTEM_FONT = "monospace";
const CUSTOM = "custom";

interface Props {
  /** CSS font-family list, as stored in the settings. */
  value: string;
  onChange: (value: string) => void;
}

/** Terminal font menu with a free text field for fonts that are not listed. */
export default function FontPicker({ value, onChange }: Props) {
  useLang();
  const listed = value === SYSTEM_FONT || FONTS.some(([, css]) => css === value);
  const [custom, setCustom] = useState(!listed);
  return (
    <span className="flex min-w-0 flex-1 flex-col gap-2">
      <select
        className={input}
        value={custom ? CUSTOM : value}
        onChange={(e) => {
          setCustom(e.target.value === CUSTOM);
          if (e.target.value !== CUSTOM) onChange(e.target.value);
        }}
      >
        {FONTS.map(([name, css]) => (
          <option key={name} value={css}>
            {name}
          </option>
        ))}
        <option value={SYSTEM_FONT}>{t("settings.font.system")}</option>
        <option value={CUSTOM}>{t("settings.font.custom")}</option>
      </select>
      {custom && (
        <input
          className={input}
          aria-label={t("settings.font.custom")}
          placeholder={t("settings.font.custom_placeholder")}
          spellCheck={false}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
    </span>
  );
}
