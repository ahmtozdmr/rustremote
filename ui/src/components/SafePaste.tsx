import { useEffect, useRef, useState } from "react";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { oddCharacters, pasteLines, riskyLines, type PasteState } from "../safePaste";
import Movable from "./Movable";
import CopyButton from "./CopyButton";

interface DialogProps {
  text: string;
  /** A switch, router or firewall: line by line is the way to go. */
  device: boolean;
  /** An empty prompt waits, which line by line needs. */
  ready: boolean;
  /** Name and address of the target. */
  name: string;
  /** Other tabs that get what is typed here. */
  mirrored: number;
  onLines: (text: string) => void;
  onAll: (text: string) => void;
  onClose: () => void;
}

const quiet = "rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-40";
const main = "rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-40";

/** Several lines on their way into a terminal: what and where to, before anything is sent. */
export function PasteDialog({ text: start, device, ready, name, mirrored, onLines, onAll, onClose }: DialogProps) {
  useLayer(ESC.dialog, onClose);
  const box = useRef<HTMLDivElement>(null);
  const [text, setText] = useState(start);
  // Not on a button: many press Enter right after pasting, and that must not send it.
  useEffect(() => box.current?.focus(), []);
  const lines = pasteLines(text);
  const empty = lines.every((line) => !line.trim());
  const byLine = device && ready;
  const risky = riskyLines(lines);
  const odd = oddCharacters(lines);
  const help = device ? lines.flatMap((line, at) => (line.includes("?") ? [at + 1] : [])) : [];
  const list = (numbers: number[]) => numbers.slice(0, 8).join(", ") + (numbers.length > 8 ? "…" : "");
  const send = () => !empty && (byLine ? onLines(text) : onAll(text));
  const buttons = [
    <button key="lines" type="button" className={byLine ? main : quiet} disabled={empty || !ready} title={t(ready ? "paste.by_line_hint" : "paste.not_ready")} onClick={() => onLines(text)}>
      {t("paste.by_line")}
    </button>,
    <button key="all" type="button" className={byLine ? quiet : main} disabled={empty} title={t("paste.all_hint")} onClick={() => onAll(text)}>
      {t("paste.all")}
    </button>,
  ];
  return (
    <div data-ask className="absolute inset-0 z-20 flex items-center justify-center bg-black/60 p-2">
      <Movable
        ref={box}
        role="dialog"
        aria-label={t("paste.title", { n: lines.length })}
        tabIndex={-1}
        className="flex max-h-full w-[40rem] max-w-full flex-col gap-3 overflow-y-auto rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm outline-none"
        onKeyDown={(e) => {
          if (e.key !== "Enter" || !e.ctrlKey) return;
          e.preventDefault();
          send();
        }}
      >
        <div>
          <h2 className="text-base font-semibold">{t("paste.title", { n: lines.length })}</h2>
          <p className="mt-1 text-slate-300">
            {t("paste.target")} <strong className="text-sky-300">{name}</strong>
          </p>
        </div>
        <textarea
          aria-label={t("paste.text")}
          className="h-56 min-h-16 w-full resize-y select-text whitespace-pre rounded-md border border-slate-700 bg-slate-950 p-2 font-mono text-xs outline-none focus:border-sky-500"
          wrap="off"
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <div className="space-y-1 text-xs">
          {risky.length > 0 && <p className="break-words text-amber-400">{t("paste.risky", { list: `${risky.slice(0, 4).join(", ")}${risky.length > 4 ? " …" : ""}` })}</p>}
          {odd.length > 0 && <p className="text-amber-400">{t("paste.odd", { lines: list(odd) })}</p>}
          {help.length > 0 && <p className="text-amber-400">{t("paste.help", { lines: list(help) })}</p>}
          {mirrored > 0 && <p className="text-amber-400">{t("paste.mirrored", { n: mirrored })}</p>}
          {device && !ready && <p className="text-amber-400">{t("paste.not_ready")}</p>}
          <p className="text-slate-500">{t(byLine ? "paste.by_line_hint" : "paste.all_hint")}</p>
        </div>
        <div className="flex flex-wrap items-center justify-end gap-2">
          <button type="button" className="mr-auto rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.cancel")}
          </button>
          {byLine ? buttons.reverse() : buttons}
        </div>
      </Movable>
    </div>
  );
}

/** Time without an answer after which the next line may be sent by hand. */
const SLOW_MS = 5000;
const DONE_MS = 5000;

interface PanelProps {
  state: PasteState;
  /** False = the terminal shows no empty prompt. */
  onResume: () => boolean;
  onForce: () => void;
  onPause: () => void;
  onEnd: () => void;
}

/** Progress of a paste that goes out line by line, and why it stands still. */
export function PastePanel({ state, onResume, onForce, onPause, onEnd }: PanelProps) {
  const { lines, done, phase, hold, sentAt } = state;
  const [slow, setSlow] = useState(false);
  const [blocked, setBlocked] = useState(false);
  useEffect(() => {
    setSlow(false);
    setBlocked(false);
    if (phase !== "waiting") return;
    const timer = window.setTimeout(() => setSlow(true), SLOW_MS);
    return () => window.clearTimeout(timer);
  }, [phase, done, sentAt]);
  const end = useRef(onEnd);
  end.current = onEnd;
  useEffect(() => {
    if (phase !== "done") return;
    const timer = window.setTimeout(() => end.current(), DONE_MS);
    return () => window.clearTimeout(timer);
  }, [phase]);

  const rest = lines.slice(done + 1);
  const button = "rounded border border-slate-600 px-2 py-0.5 hover:bg-slate-800";
  if (phase === "done") {
    return (
      <div role="status" className="absolute right-2 top-2 z-10 rounded-md border border-emerald-800 bg-slate-900 px-3 py-1.5 text-xs text-emerald-400 shadow">
        ✓ {t("paste.done", { n: lines.length })}
      </div>
    );
  }
  return (
    <div
      role={hold ? "alert" : "status"}
      data-paste={phase}
      className={`absolute right-2 top-2 z-10 w-[30rem] max-w-[calc(100%-1rem)] space-y-2 rounded-lg border bg-slate-900 p-3 text-xs shadow-xl ${hold ? "border-amber-600" : "border-slate-700"}`}
    >
      <div className="flex items-center gap-2">
        <span className="mr-auto font-semibold tabular-nums">{t(hold ? "paste.held" : "paste.running", { done: done + 1, n: lines.length })}</span>
        {!hold && (
          <button type="button" className={button} onClick={onPause}>
            {t("paste.pause")}
          </button>
        )}
        {!hold && slow && (
          <button type="button" className={button} title={t("paste.force_hint")} onClick={onForce}>
            {t("paste.force")}
          </button>
        )}
        {hold && hold.kind !== "closed" && (
          <button type="button" className="rounded bg-sky-600 px-2.5 py-0.5 font-medium text-white hover:bg-sky-500" onClick={() => setBlocked(!onResume())}>
            {t(rest.length > 0 ? "paste.resume" : "paste.finish")}
          </button>
        )}
        <button type="button" className={button} onClick={onEnd}>
          {t("paste.end")}
        </button>
      </div>
      {hold && <p className="text-amber-300">{t(`paste.hold.${hold.kind}`)}</p>}
      <code className="block truncate rounded bg-slate-950 px-2 py-1 text-slate-200" title={lines[done]}>
        {lines[done] || "\u00a0"}
      </code>
      {!hold && slow && <p className="text-slate-400">{t("paste.slow")}</p>}
      {hold?.text && <pre className="max-h-28 select-text overflow-auto whitespace-pre-wrap rounded bg-slate-950 p-2 font-mono text-red-300">{hold.text}</pre>}
      {blocked && <p className="text-red-400">{t("paste.no_prompt")}</p>}
      {hold && rest.length > 0 && (
        <details>
          <summary className="cursor-pointer text-slate-400">{t("paste.rest", { n: rest.length })}</summary>
          <div className="mt-1 flex items-start gap-1">
            <pre className="max-h-32 min-w-0 flex-1 select-text overflow-auto rounded bg-slate-950 p-2 font-mono text-slate-300">{rest.join("\n")}</pre>
            <CopyButton text={rest.join("\n")} />
          </div>
        </details>
      )}
    </div>
  );
}
