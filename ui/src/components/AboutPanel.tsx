import { useState } from "react";
import { api, errorText, type AppInfo, type UpdateInfo } from "../api";
import { t } from "../i18n";
import { LIBRARIES } from "../libraries";
import { runMode } from "../runMode";
import CopyButton from "./CopyButton";
import Logo from "./Logo";
import UpdateCheck from "./UpdateCheck";

// The app opens nothing outside these pages, see `is_project_url` in `crates/core/src/update.rs`.
const DEVELOPER = "https://github.com/ahmtozdmr";
const REPOSITORY = `${DEVELOPER}/rustremote`;
const WEBSITE = "https://rustremote.app/";
// Shown as text to copy: a mail link does nothing useful without a mail program.
const EMAIL = "info@rustremote.app";

/** Page of the project, shown without "https://" and opened in the default browser. */
function ProjectLink({ url, label }: { url: string; label?: string }) {
  const [error, setError] = useState<string | null>(null);
  async function open() {
    setError(null);
    try {
      await api.openProjectLink(url);
    } catch (err) {
      setError(errorText(err));
    }
  }
  return (
    <>
      <button type="button" title={url} className="break-all text-left text-sky-400 hover:underline" onClick={() => void open()}>
        {label ?? url.replace("https://", "").replace(/\/$/, "")}
      </button>
      {error && <span className="ml-2 text-red-400">{error}</span>}
    </>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-md border border-slate-800 p-3">
      <h4 className="mb-1 text-xs font-semibold uppercase tracking-wide text-slate-300">{title}</h4>
      <div className="text-xs text-slate-300">{children}</div>
    </section>
  );
}

/** Settings > About: name, logo, version and data location from the running app. */
export default function AboutPanel({ info, onUpdate }: { info: AppInfo | null; onUpdate: (update: UpdateInfo) => void }) {
  return (
    <div className="space-y-5">
      <div className="flex items-center gap-4">
        <Logo size={64} />
        <div>
          <h3 className="text-xl font-semibold text-sky-400">RustRemote</h3>
          <p className="text-slate-400">{info ? t("about.version", { version: info.version }) : "…"}</p>
          <UpdateCheck onUpdate={onUpdate} />
          {info?.store && <p className="mt-2 text-xs text-slate-500">{t("update.store")}</p>}
        </div>
      </div>

      <section className="rounded-md border border-slate-800 p-3">
        <h4 className="mb-2 text-xs font-semibold uppercase tracking-wide text-slate-300">{t("about.runtime")}</h4>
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

      <Section title={t("about.developer")}>
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
          <dt className="text-slate-500">{t("about.publisher")}</dt>
          <dd className="select-text">Ozdemir Labs</dd>
          <dt className="text-slate-500">{t("about.website")}</dt>
          <dd>
            <ProjectLink url={WEBSITE} />
          </dd>
          <dt className="text-slate-500">GitHub</dt>
          <dd>
            <ProjectLink url={DEVELOPER} />
          </dd>
          <dt className="text-slate-500">{t("about.email")}</dt>
          <dd className="flex items-center gap-1">
            <span className="select-all break-all">{EMAIL}</span>
            <CopyButton text={EMAIL} />
          </dd>
          <dt className="text-slate-500">{t("about.feedback")}</dt>
          <dd>
            <ProjectLink url={`${REPOSITORY}/issues`} />
          </dd>
        </dl>
      </Section>
      <Section title={t("about.source")}>
        <ProjectLink url={REPOSITORY} />
      </Section>
      <Section title={t("about.changelog")}>
        <ProjectLink url={`${REPOSITORY}/releases`} label={t("about.changelog_link")} />
      </Section>
      <Section title={t("about.license")}>MIT OR Apache-2.0 · Copyright (c) 2026 RustRemote Contributors</Section>

      <section className="rounded-md border border-slate-800 p-3">
        <h4 className="mb-1 text-xs font-semibold uppercase tracking-wide text-slate-300">{t("about.libraries")}</h4>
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
