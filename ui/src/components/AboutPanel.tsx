import type { AppInfo, UpdateInfo } from "../api";
import { t } from "../i18n";
import { LIBRARIES } from "../libraries";
import { runMode } from "../runMode";
import Logo from "./Logo";
import UpdateCheck from "./UpdateCheck";

/**
 * Sections to be filled in later (developer/contact, source code, release
 * notes). Each entry renders as its own block; give it
 * `content` when the information is decided. Nothing here is guessed.
 */
const FUTURE_SECTIONS: { titleKey: string; content?: React.ReactNode }[] = [
  { titleKey: "about.developer" },
  { titleKey: "about.license", content: <p className="text-xs text-slate-300">MIT OR Apache-2.0 · Copyright (c) 2026 RustRemote Contributors</p> },
  { titleKey: "about.source" },
  { titleKey: "about.changelog" },
];

/** Settings > About: name, logo, version and data location from the running app. */
export default function AboutPanel({ info, onUpdate }: { info: AppInfo | null; onUpdate: (update: UpdateInfo) => void }) {
  return (
    <div className="space-y-5">
      <div className="flex items-center gap-4">
        <Logo size={64} />
        <div>
          <h3 className="text-xl font-semibold text-sky-400">RustRemote</h3>
          <p className="text-slate-400">{info ? t("about.version", { version: info.version }) : "…"}</p>
          {info?.store ? <p className="mt-2 text-xs text-slate-500">{t("update.store")}</p> : <UpdateCheck onUpdate={onUpdate} />}
        </div>
      </div>

      <section className="rounded-md border border-slate-800 p-3">
        <h4 className="mb-2 text-xs font-semibold uppercase tracking-wide text-slate-500">{t("about.runtime")}</h4>
        {info ? (
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            <dt className="text-slate-500">{t("settings.run_mode")}</dt>
            <dd>{runMode(info)}</dd>
            <dt className="text-slate-500">{t("settings.data_dir")}</dt>
            <dd className="select-all break-all font-mono text-xs text-slate-300">{info.dataDir}</dd>
          </dl>
        ) : (
          <p className="text-slate-500">…</p>
        )}
      </section>

      {FUTURE_SECTIONS.map(({ titleKey, content }) => (
        <section key={titleKey} className="rounded-md border border-slate-800 p-3">
          <h4 className="mb-1 text-xs font-semibold uppercase tracking-wide text-slate-500">{t(titleKey)}</h4>
          {content ?? <p className="text-xs text-slate-600">{t("about.not_yet")}</p>}
        </section>
      ))}

      <section className="rounded-md border border-slate-800 p-3">
        <h4 className="mb-1 text-xs font-semibold uppercase tracking-wide text-slate-500">{t("about.libraries")}</h4>
        <p className="mb-3 text-xs text-slate-500">{t("about.libraries_hint")}</p>
        <div className="space-y-3">
          {LIBRARIES.map(({ titleKey, items }) => (
            <div key={titleKey}>
              <h5 className="mb-1 text-xs font-semibold text-slate-300">{t(titleKey)}</h5>
              <ul className="space-y-0.5 text-xs">
                {items.map((lib) => (
                  <li key={lib.name} className="grid grid-cols-[1fr_5rem_9rem] gap-2">
                    <span className="select-text truncate font-mono text-slate-300">{lib.name}</span>
                    <span className="text-slate-400">{lib.version}</span>
                    <span className="text-slate-500">{lib.license}</span>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
}
