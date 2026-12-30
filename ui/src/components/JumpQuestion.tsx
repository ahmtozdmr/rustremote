import { useEffect, useState } from "react";
import { api, type DeviceLogin, type JumpAnswer, type Tree } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { listenHere } from "../tabWindows";
import LoginQuestions from "./LoginQuestions";
import PasswordPrompt from "./PasswordPrompt";
import ServerIdentityPrompt from "./ServerIdentityPrompt";

/** What a jump server needs before the host behind it can be reached, see `jump.rs`. */
export type JumpQuestionData = {
  id: string;
  /** The saved host. */
  node: string;
  name: string;
  host: string;
  port: number;
} & (
  | { kind: "login"; noUsername: boolean; noPassword: boolean; choices: DeviceLogin[] }
  | { kind: "prompts"; title: string; text: string; prompts: { text: string; hidden: boolean }[] }
  | { kind: "key"; fingerprint: string; changed: boolean }
);

/** Questions that wait for an answer, oldest first. */
export function useJumpQuestions(): [JumpQuestionData | undefined, (id: string, answer: JumpAnswer | null) => void] {
  const [open, setOpen] = useState<JumpQuestionData[]>([]);
  useEffect(() => {
    const drop = (id: string) => setOpen((all) => all.filter((q) => q.id !== id));
    const asked = listenHere<JumpQuestionData>("jump-question", (question) => setOpen((all) => [...all, question]));
    // The tab was closed, or nobody answered for too long.
    const over = listenHere<string>("jump-question-over", drop);
    return () => {
      asked.stop();
      over.stop();
    };
  }, []);
  const answer = (id: string, given: JumpAnswer | null) => {
    setOpen((all) => all.filter((q) => q.id !== id));
    void api.jumpAnswer(id, given).catch(() => undefined);
  };
  return [open[0], answer];
}

interface Props {
  question: JumpQuestionData;
  onAnswer: (answer: JumpAnswer | null) => void;
  /** Tree after the login was saved. */
  onTree: (tree: Tree) => void;
}

export default function JumpQuestion({ question, onAnswer, onTree }: Props) {
  useLayer(ESC.dialog, () => onAnswer(null));
  const { host, port, name } = question;
  if (question.kind === "key") {
    const code = question.changed ? "host_key_changed" : "host_key_unknown";
    return (
      <div className="fixed inset-0 z-50" data-jump-question="key">
        <ServerIdentityPrompt error={{ code, message: "", host, port, fingerprint: question.fingerprint }} note={t("jump.key_of", { name })} onTrust={() => onAnswer({ trust: true })} onCancel={() => onAnswer(null)} />
      </div>
    );
  }
  return (
    <div className="fixed inset-0 z-50 flex flex-col items-center justify-center gap-2 bg-black/60" data-jump-question={question.kind}>
      <p className="max-w-md rounded-md bg-slate-900 px-3 py-1.5 text-center text-sm text-slate-200">{t("jump.login_at", { name, addr: `${host}:${port}` })}</p>
      {question.kind === "prompts" ? (
        <LoginQuestions question={question} focus onAnswer={(answers) => onAnswer(answers && { answers })} />
      ) : (
        <>
          <PasswordPrompt
            target={{ kind: "node", id: question.node }}
            missing={{ username: question.noUsername, password: question.noPassword, choices: question.choices }}
            always
            onTree={onTree}
            onDone={(login) => onAnswer(login && { login })}
          />
          <button type="button" className="rounded-md bg-slate-900 px-3 py-1.5 text-sm text-slate-300 hover:bg-slate-800" onClick={() => onAnswer(null)}>
            {t("common.cancel")}
          </button>
        </>
      )}
    </div>
  );
}
