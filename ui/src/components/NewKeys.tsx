import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { t } from "../i18n";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { listenHere } from "../tabWindows";
import Movable from "./Movable";

/** New SSH servers of a job on many hosts, see `new_keys.rs`. */
export interface NewKeysQuestion {
  id: string;
  keys: { host: string; port: number; fingerprint: string }[];
}

/** Questions that wait for an answer, oldest first. */
export function useNewKeys(): [NewKeysQuestion | undefined, (id: string, trust: boolean) => void] {
  const [open, setOpen] = useState<NewKeysQuestion[]>([]);
  useEffect(() => {
    const drop = (id: string) => setOpen((all) => all.filter((q) => q.id !== id));
    const asked = listenHere<NewKeysQuestion>("new-host-keys", (question) => setOpen((all) => [...all, question]));
    // Stopped, or nobody answered for too long.
    const over = listenHere<string>("new-host-keys-over", drop);
    return () => {
      asked.stop();
      over.stop();
    };
  }, []);
  const answer = (id: string, trust: boolean) => {
    setOpen((all) => all.filter((q) => q.id !== id));
    void api.newKeysAnswer(id, trust).catch(() => undefined);
  };
  return [open[0], answer];
}

/** One question for all new servers of a job. */
export default function NewKeys({ question, onAnswer }: { question: NewKeysQuestion; onAnswer: (trust: boolean) => void }) {
  const skip = useRef<HTMLButtonElement>(null);
  useLayer(ESC.dialog, () => onAnswer(false));
  // It comes up while something else is being typed: Enter must not trust.
  useEffect(() => skip.current?.focus(), []);
  const title = t("newkeys.title", { n: question.keys.length });
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60">
      <Movable role="alertdialog" aria-label={title} data-new-keys className="flex max-h-[80vh] w-[44rem] max-w-[94vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">{title}</h2>
        <p className="text-slate-300">{t("newkeys.text")}</p>
        <ul className="min-h-0 flex-1 select-text space-y-1 overflow-y-auto rounded border border-slate-800 bg-slate-950 p-2 font-mono text-xs">
          {question.keys.map((key) => (
            <li key={`${key.host}:${key.port} ${key.fingerprint}`} className="flex flex-wrap gap-x-3">
              <span className="min-w-48 text-slate-200">
                {key.host}:{key.port}
              </span>
              <span className="break-all text-slate-400">{key.fingerprint}</span>
            </li>
          ))}
        </ul>
        <div className="flex justify-end gap-2">
          <button ref={skip} type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={() => onAnswer(false)}>
            {t("newkeys.skip")}
          </button>
          <button type="button" className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500" onClick={() => onAnswer(true)}>
            {t("newkeys.trust")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
