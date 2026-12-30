import type { TreeNode } from "../api";
import { t } from "../i18n";
import { searchNodes } from "../search";
import AddHost from "./AddHost";

const CHOICES = 8;

interface Props {
  /** Id of the jump server; null = connect directly. */
  value: string | null;
  /** All hosts, to name the chosen one. */
  nodes: TreeNode[];
  /** Hosts to choose from. */
  choices: TreeNode[];
  onChange: (value: string | null) => void;
}

/** Chooses the SSH host that connections go through. */
export default function JumpInput({ value, nodes, choices, onChange }: Props) {
  if (value) {
    const node = nodes.find((one) => one.id === value);
    return (
      <div className="flex items-center gap-2">
        <span data-jump-server className={`min-w-0 truncate py-1.5 ${node ? "" : "text-amber-400"}`}>
          {node ? node.name : t("jump.gone")} {node && <span className="text-xs text-slate-500">{node.host}</span>}
        </span>
        <button type="button" data-jump-clear className="shrink-0 text-xs text-sky-400 hover:underline disabled:hidden" onClick={() => onChange(null)}>
          {t("jump.remove")}
        </button>
      </div>
    );
  }
  return (
    <AddHost
      name="jump-host"
      label={t("tunnel.pick_server")}
      none={t("tunnel.no_match")}
      choicesFor={(typed) => searchNodes(choices, typed).slice(0, CHOICES).map((node) => ({ key: node.id, label: node.name, detail: node.host ?? "", value: node.id, known: false }))}
      onAdd={onChange}
    />
  );
}
