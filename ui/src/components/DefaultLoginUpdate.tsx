import { useMemo, useState } from "react";
import type { LoginCarrier, Tree } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { NodeIcon } from "../icons";
import { t, useLang } from "../i18n";
import Movable from "./Movable";

interface Props {
  tree: Tree;
  carriers: LoginCarrier[];
  busy: boolean;
  /** Save the default login, and give it to these hosts and folders too. */
  onSave: (ids: string[]) => void;
  onCancel: () => void;
}

/** Before a new default login is saved: the hosts and folders that store the old one themselves. */
export default function DefaultLoginUpdate({ tree, carriers, busy, onSave, onCancel }: Props) {
  useLang();
  useLayer(ESC.dialog, onCancel);
  const byId = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  // A shared password alone may be a coincidence: those are for the person to tick.
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set(carriers.filter((c) => c.sameLogin).map((c) => c.id)));

  function toggle(id: string, on: boolean) {
    const next = new Set(ticked);
    if (on) next.add(id);
    else next.delete(id);
    setTicked(next);
  }

  const group = (list: LoginCarrier[], title: string, hint: string) =>
    list.length > 0 && (
      <section className="mb-3">
        <label className="flex items-center gap-2 font-medium">
          <input
            type="checkbox"
            className="accent-sky-500"
            checked={list.every((c) => ticked.has(c.id))}
            onChange={(e) => {
              const next = new Set(ticked);
              for (const c of list) {
                if (e.target.checked) next.add(c.id);
                else next.delete(c.id);
              }
              setTicked(next);
            }}
          />
          {title}
        </label>
        <p className="mb-1 pl-6 text-xs text-slate-500">{hint}</p>
        <ul>
          {list.map((c) => {
            const node = byId.get(c.id);
            if (!node) return null;
            const folder = node.isFolder;
            return (
              <li key={c.id}>
                <label className="flex items-center gap-2 rounded px-1 py-1 pl-6 hover:bg-slate-800">
                  <input type="checkbox" className="accent-sky-500" checked={ticked.has(c.id)} onChange={(e) => toggle(c.id, e.target.checked)} />
                  <NodeIcon icon={node.icon} protocol={node.protocol} isFolder={folder} size={14} className="shrink-0 text-slate-400" />
                  <span className="min-w-0 truncate" title={[...c.path, node.name].join(" / ")}>
                    {c.path.length > 0 && <span className="text-slate-500">{c.path.join(" / ")} / </span>}
                    {node.name}
                  </span>
                  <span className="ml-auto shrink-0 text-xs text-slate-500">
                    {!folder ? c.username : c.otherUsers > 0 ? t("deflogin.folder_mixed", { n: c.hosts, m: c.otherUsers }) : t("deflogin.folder", { n: c.hosts })}
                  </span>
                </label>
              </li>
            );
          })}
        </ul>
      </section>
    );

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-modal="true" aria-labelledby="deflogin-title" className="flex max-h-[80vh] w-[38rem] max-w-[92vw] flex-col rounded-xl border border-slate-700 bg-slate-900 p-6 text-sm">
        <h2 id="deflogin-title" className="text-base font-semibold">{t("deflogin.title")}</h2>
        <p className="mb-3 mt-1 text-xs text-slate-400">{t("deflogin.info")}</p>
        <div className="min-h-0 flex-1 overflow-y-auto">
          {group(carriers.filter((c) => c.sameLogin), t("deflogin.same"), t("deflogin.same_hint"))}
          {group(carriers.filter((c) => !c.sameLogin), t("deflogin.other"), t("deflogin.other_hint"))}
        </div>
        <div className="mt-4 flex items-center justify-end gap-2">
          <button type="button" className="mr-auto rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onCancel}>
            {t("common.cancel_btn")}
          </button>
          <button type="button" disabled={busy} className="rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50" onClick={() => onSave([])}>
            {t("deflogin.only_default")}
          </button>
          <button
            type="button"
            autoFocus
            disabled={busy || ticked.size === 0}
            className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50"
            onClick={() => onSave([...ticked])}
          >
            {t("deflogin.update", { n: ticked.size })}
          </button>
        </div>
      </Movable>
    </div>
  );
}
