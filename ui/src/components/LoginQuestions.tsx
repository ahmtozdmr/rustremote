import { useRef } from "react";
import type { LoginQuestion } from "../api";
import { t } from "../i18n";
import Movable from "./Movable";

interface Props {
  question: LoginQuestion;
  /** Take the keyboard; not while the user types into another terminal in view. */
  focus: boolean;
  /** One answer per prompt; null cancels the login. */
  onAnswer: (answers: string[] | null) => void;
}

/**
 * What an SSH server asks during the login. The answers stay in the input
 * elements, never in React state, and are cleared once handed on.
 */
export default function LoginQuestions({ question, focus, onAnswer }: Props) {
  const form = useRef<HTMLFormElement>(null);

  function finish(send: boolean) {
    const inputs = [...(form.current?.querySelectorAll("input") ?? [])];
    const answers = inputs.map((input) => input.value);
    for (const input of inputs) input.value = "";
    onAnswer(send ? answers : null);
  }

  return (
    <Movable
      as="form"
      ref={form}
      role="dialog"
      aria-label={t("question.title")}
      className="w-96 space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm shadow-xl"
      autoComplete="off"
      onSubmit={(e) => {
        e.preventDefault();
        finish(true);
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        finish(false);
      }}
    >
      <h2 className="font-semibold">{t("question.title")}</h2>
      {(question.title || question.text) && (
        <p className="max-h-40 select-text overflow-auto whitespace-pre-wrap break-words rounded bg-black/30 p-2 text-xs text-slate-300">
          {[question.title, question.text].filter(Boolean).join("\n")}
        </p>
      )}
      {question.prompts.map((prompt, i) => (
        <label key={i} className="block break-words text-slate-300">
          {prompt.text || t("question.answer", { n: i + 1 })}
          <input
            autoFocus={focus && i === 0}
            type={prompt.hidden ? "password" : "text"}
            autoComplete="off"
            spellCheck={false}
            className="mt-1 w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 outline-none focus:border-sky-500"
          />
        </label>
      ))}
      <p className="text-xs text-slate-500">{t("question.info")}</p>
      <div className="flex justify-end gap-2">
        <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={() => finish(false)}>
          {t("common.cancel")}
        </button>
        <button type="submit" className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500">
          {t("question.send")}
        </button>
      </div>
    </Movable>
  );
}
