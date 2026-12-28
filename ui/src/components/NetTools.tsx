import { t } from "../i18n";

export interface NetTool {
  id: "monitor" | "scan" | "trace" | "template" | "tftp" | "smb" | "tunnel";
  run: () => void;
}

/** Buttons for the network tools that have a window of their own. */
export default function NetTools({ tools }: { tools: NetTool[] }) {
  return (
    <div className="space-y-1.5">
      {tools.map(({ id, run }) => (
        <button key={id} type="button" data-net-tool={id} className="block w-full rounded-md border border-slate-700 px-3 py-1.5 text-left hover:border-slate-600 hover:bg-slate-800" onClick={run}>
          <span className="block">{t(`nettools.${id}`)}</span>
          <span className="block text-xs text-slate-500">{t(`nettools.${id}_hint`)}</span>
        </button>
      ))}
    </div>
  );
}
