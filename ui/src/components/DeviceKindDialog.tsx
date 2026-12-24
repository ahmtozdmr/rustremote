import { useState, type FormEvent } from "react";
import { errorText, type Inh, type Tree, type TreeNode } from "../api";
import { deviceKinds } from "../deviceKind";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import Movable from "./Movable";
import { DeviceKindInput, kindTitle } from "./DeviceKindInput";

/** Says what a host is, or what the hosts of a folder are. */
export default function DeviceKindDialog({ node, tree, onSave, onClose }: { node: TreeNode; tree: Tree; onSave: (kind: Inh<string | null>) => Promise<void>; onClose: () => void }) {
  useLayer(ESC.dialog, onClose);
  const parent = tree.nodes.find((n) => n.id === node.parent);
  const above = parent?.deviceKind ?? null;
  const [kind, setKind] = useState<Inh<string | null>>(node.ownDeviceKind ? { value: node.deviceKind ?? null } : "inherit");
  const [error, setError] = useState<string | null>(null);
  const found = deviceKinds(tree).get(node.id);

  async function submit(e: FormEvent) {
    e.preventDefault();
    try {
      await onSave(kind);
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable as="form" role="dialog" aria-label={t("kind.label")} data-kind-dialog onMouseDown={(e) => e.stopPropagation()} onSubmit={submit} className="w-[26rem] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="font-semibold">
          {t("kind.label")}
          <span className="block truncate text-xs font-normal text-slate-500">{node.name}</span>
        </h2>
        <DeviceKindInput autoFocus value={kind} inherited={above} onChange={setKind} />
        {found && found.from !== "set" && <p className="text-xs text-sky-300">{t(`kind.from_${found.from}`, { kind: kindTitle(found.id) })}</p>}
        <p className="text-xs text-slate-500">{t(node.isFolder ? "kind.hint_folder" : "kind.hint")}</p>
        {error && <p className="text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button type="submit" className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500">
            {t("common.save")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
