import type { TreeNode } from "../api";
import { t } from "../i18n";
import { addressProblem, looksLikeAddress, parseAddresses, type MonitorTarget } from "../monitor";
import { searchNodes } from "../search";
import AddHost, { type Choice } from "./AddHost";

const CHOICES = 8;

const NONE: ReadonlySet<string> = new Set();

interface Props {
  /** Saved hosts and folders. */
  nodes: TreeNode[];
  /** Those of them that can be picked. */
  targetsOf: (nodes: TreeNode[]) => MonitorTarget[];
  onPick: (targets: MonitorTarget[]) => void;
  /** Ids that are in the list already; without it one host is picked, not a list. */
  known?: ReadonlySet<string>;
  label: string;
  /** Text key of the entry for a typed `{address}`. */
  action: string;
  autoFocus?: boolean;
}

/** Search field for saved hosts that also takes any address. */
export default function HostPicker({ nodes, targetsOf, onPick, known, label: title, action, autoFocus }: Props) {
  const one = known === undefined;
  const watched = known ?? NONE;
  function choicesFor(typed: string): Choice<MonitorTarget[]>[] {
    const saved = targetsOf(searchNodes(nodes, typed).filter((node) => !node.isFolder))
      .slice(0, CHOICES)
      .map((target) => ({ key: target.id, label: target.name, detail: target.host, value: [target], known: watched.has(target.id) }));
    const targets = parseAddresses(typed);
    if (targets.length === 0 || (one && targets.length > 1)) return saved;
    const label = t(action, { address: targets.length > 3 ? t("monitor.addresses", { n: targets.length }) : targets.map((target) => target.name).join(", ") });
    const other = { key: "typed", label, detail: t("monitor.not_saved"), value: targets, known: targets.every((target) => watched.has(target.id)) };
    // An address is meant as typed, unless a saved host has exactly this one.
    const own = saved.some((choice) => choice.detail.toLowerCase() === typed.toLowerCase());
    return looksLikeAddress(typed) && !own ? [other, ...saved] : [...saved, other];
  }
  function noteFor(typed: string): string | null {
    const problem = addressProblem(typed);
    return problem && t(problem === "broken" ? "error.bad_ip" : "monitor.unfinished");
  }
  return <AddHost name={one ? "trace-host" : "monitor-add"} label={title} autoFocus={autoFocus} none={t("monitor.add_none")} button={t(one ? "trace.start" : "monitor.add_button")} noteFor={noteFor} choicesFor={choicesFor} onAdd={onPick} />;
}
