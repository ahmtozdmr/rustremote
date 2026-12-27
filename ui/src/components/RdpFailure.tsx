import type { ReactNode } from "react";
import type { DisconnectKind } from "../api";
import { t } from "../i18n";
import { asText, explain } from "../rdpProblem";
import CopyButton from "./CopyButton";

interface Props {
  kind: DisconnectKind;
  /** Code and technical text, for searching and support. */
  detail: string;
  /** Buttons. */
  children: ReactNode;
}

/** Why an RDP connection failed: what happened, what can be the cause and what to try. */
export default function RdpFailure({ kind, detail, children }: Props) {
  const explanation = explain(kind, t);
  return (
    <div role="alert" data-rdp-problem={kind} className="m-4 max-h-[95%] w-[36rem] max-w-[92%] space-y-3 overflow-auto rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm text-slate-300">
      <p className="select-text font-semibold text-slate-100">{explanation.title}</p>
      <p className="select-text">{explanation.text}</p>
      <ul className="list-disc select-text space-y-1 pl-5">
        {explanation.steps.map((step) => (
          <li key={step}>{step}</li>
        ))}
      </ul>
      <p title={detail} className="line-clamp-2 select-text whitespace-pre-wrap break-words text-xs text-slate-500">{detail}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <CopyButton text={asText(explanation, detail)} label={t("common.copy")} className="mr-auto rounded-md border border-slate-600 px-3 py-1.5 text-slate-200 hover:bg-slate-800" />
        {children}
      </div>
    </div>
  );
}
