// The main window and the windows of single tabs talk through these events.
// A tab's window only draws the terminal: the tab itself lives in the main window.
import { emitTo } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { Address } from "./address";
import type { KeyExchange, Target } from "./api";
import type { SendResult, TabStatus, TerminalPrefs } from "./components/TerminalView";
import type { WatchState } from "./deviceWatch";
import type { Look } from "./looks";
import type { PasteState } from "./safePaste";
import type { ThemeDef } from "./themes";

/** What the window of a tab shows; sent again whenever it changes. */
export interface WindowTab {
  title: string;
  address: string;
  /** Colour mark of the host. */
  color: string | null;
  target: Target;
  status: TabStatus;
  sessionId: string | null;
  attempt: number;
  log: boolean | null;
  logPath: string | null;
  /** Commands typed in the main window reach this terminal too; `mirror`: and the keys typed here reach others. */
  broadcast: "off" | "on" | "mirror";
  /** Other tabs that get what is typed here. */
  mirrored: number;
  /** Changes on the device that are not final yet. */
  watch: WatchState;
  /** Changes that are not saved are shown. */
  unsavedWarning: boolean;
  lang: string;
  theme: ThemeDef;
  look: Look;
  advanced: boolean;
  /** Title bar; null follows the system. */
  windowTheme: "dark" | "light" | null;
  prefs: TerminalPrefs;
  /** The vault is locked: the window shows nothing of the session. */
  locked: boolean;
}

/** What a terminal tells the app, wherever it is drawn. */
export interface TerminalReports {
  onStatus: TabStatus;
  onSession: string | null;
  onInput: string;
  onSftpSupport: boolean;
  onServerId: string;
  onWeakCrypto: string[];
  onKeyExchange: KeyExchange;
  onLog: string | null;
  onPaste: PasteState | null;
  onWatch: WatchState;
  onAddress: Address | null;
}
export type TerminalCallbacks = { [K in keyof TerminalReports]: (value: TerminalReports[K]) => void };

/** From a tab's window to the main window. */
export type FromTab = { key: string } & (
  | { [K in keyof TerminalReports]: { type: K; value: TerminalReports[K] } }[keyof TerminalReports]
  /** A login typed there was saved: the tree has changed. */
  | { type: "tree" }
  /** "Reconnect" was pressed there. */
  | { type: "reconnect" }
  /** Somebody works there: no automatic lock. */
  | { type: "active" }
  | { type: "sent"; id: number; result: SendResult }
);

/** From the main window to a tab's window. */
export type ToTab = { type: "send"; id: number; text: string; run: boolean } | { type: "back" };

const FROM_TAB = "tab-window-report";
const TO_TAB = "tab-window-order";
/** Sent by the backend, see `tab_window.rs`. */
export const PROPS_EVENT = "tab-window-props";
export const BACK_EVENT = "tab-window-back";

/** Title bar of a tab's window. */
export const windowTitle = (title: string) => `${title} - RustRemote`;

const label = (key: string) => `tab-${key}`;

/** Listen to events sent to this window. The result ends it, also before it has begun. */
export function listenHere<T>(event: string, handler: (payload: T) => void): { ready: Promise<unknown>; stop: () => void } {
  const ready = getCurrentWebview().listen<T>(event, (e) => handler(e.payload));
  return { ready, stop: () => void ready.then((unlisten) => unlisten()) };
}

export const report = (message: FromTab) => void emitTo("main", FROM_TAB, message).catch(() => undefined);
export const onReport = (handler: (message: FromTab) => void) => listenHere(FROM_TAB, handler).stop;
export const order = (key: string, message: ToTab) => emitTo(label(key), TO_TAB, message);
export const onOrder = (handler: (message: ToTab) => void) => listenHere(TO_TAB, handler);

/** Answer of a tab's window that does not come any more. */
const ANSWER_LIMIT_MS = 3000;
let nextId = 0;
const waiting = new Map<number, (result: SendResult) => void>();

/** Send a command to the terminal in the window of tab `key`. */
export function sendToWindow(key: string, text: string, run: boolean): Promise<SendResult> {
  const id = ++nextId;
  return new Promise<SendResult>((resolve) => {
    const done = (result: SendResult) => {
      waiting.delete(id);
      resolve(result);
    };
    waiting.set(id, done);
    window.setTimeout(done, ANSWER_LIMIT_MS, "closed");
    order(key, { type: "send", id, text, run }).catch(() => done("closed"));
  });
}

export const answered = (id: number, result: SendResult) => waiting.get(id)?.(result);
