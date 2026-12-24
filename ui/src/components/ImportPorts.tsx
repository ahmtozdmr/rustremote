import { t } from "../i18n";
import { chooseUnknown, converted, PORT_TARGETS, targetOf, unknownChoice, type PortChoices, type PortGroup, type PortTarget } from "../importPorts";

const select = "rounded-md border border-slate-700 bg-slate-950 px-2 py-1 outline-none focus:border-sky-500";
const portName = (port: number) => (port === 0 ? t("import.no_port") : String(port));
const sum = (groups: PortGroup[]) => groups.reduce((n, g) => n + g.hosts, 0);

interface Props {
  groups: PortGroup[];
  choices: PortChoices;
  onChange: (choices: PortChoices) => void;
}

/** Protocols for hosts that came with a port only: one row per port. */
export function PortChoice({ groups, choices, onChange }: Props) {
  if (groups.length === 0) return null;
  const unknown = groups.filter((g) => !g.known);
  const options = PORT_TARGETS.map((p) => (
    <option key={p.id} value={p.id}>
      {p.label}
    </option>
  ));
  return (
    <section className="flex flex-col gap-2 rounded-md border border-slate-800 p-2 text-xs">
      <p className="text-slate-300">{t("import.by_port", { n: sum(groups) })}</p>
      {unknown.length > 0 && (
        <label className="flex flex-wrap items-center gap-2 text-amber-400">
          <span className="min-w-0 flex-1">{t("import.unknown_ports", { n: sum(unknown) })}</span>
          <select className={select} value={unknownChoice(groups, choices)} onChange={(e) => onChange(chooseUnknown(groups, choices, e.target.value as PortTarget))}>
            <option value="" disabled>
              {t("import.ports_differ")}
            </option>
            {options}
          </select>
        </label>
      )}
      {unknown.some((g) => g.port === 23) && <p className="text-slate-500">{t("import.port_23")}</p>}
      <table className="w-full">
        <thead>
          <tr className="text-left text-slate-500">
            <th className="pr-3 font-normal">{t("import.port")}</th>
            <th className="pr-3 font-normal">{t("import.hosts")}</th>
            <th className="font-normal">{t("import.protocol")}</th>
          </tr>
        </thead>
        <tbody>
          {groups.map((g) => (
            <tr key={g.port} className="border-t border-slate-800">
              <td className={`whitespace-nowrap py-1 pr-3 ${g.known ? "" : "text-amber-400"}`}>{portName(g.port)}</td>
              <td className="w-full max-w-0 truncate py-1 pr-3 text-slate-400" title={g.names.join("\n")}>
                <span className="text-slate-200">{g.hosts}</span> · {g.names.join(", ")}
                {g.hosts > g.names.length && "…"}
              </td>
              <td className="py-1 pr-1">
                <select
                  className={select}
                  aria-label={t("import.protocol_of", { port: portName(g.port) })}
                  value={targetOf(g, choices)}
                  onChange={(e) => onChange({ ...choices, [g.port]: e.target.value as PortTarget })}
                >
                  {options}
                </select>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/** What the hosts with a port only became. */
export function PortResult({ groups }: { groups: PortGroup[] }) {
  if (groups.length === 0) return null;
  return (
    <div className="text-xs text-slate-300">
      <p>{t("import.by_port_done", { n: sum(groups) })}</p>
      <ul className="list-disc pl-5 text-slate-400">
        {converted(groups).map((c) => (
          <li key={c.target}>
            {t("import.by_port_row", {
              protocol: PORT_TARGETS.find((p) => p.id === c.target)?.label ?? c.target,
              n: c.hosts,
              ports: c.ports.slice(0, 8).map(portName).join(", ") + (c.ports.length > 8 ? "…" : ""),
            })}
          </li>
        ))}
      </ul>
    </div>
  );
}
