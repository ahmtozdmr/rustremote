import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { SerializeAddon } from "@xterm/addon-serialize";
import { WebglAddon } from "@xterm/addon-webgl";
import { getLang, t } from "../i18n";
import { waitsForKey } from "../commands";
import { drawHandover, RecentOutput, trackModes, unfinished, type Handover } from "../handover";
import { waitingPrompt } from "../cli";
import { continueBelow, leaveOldSession } from "../terminalReconnect";
import { clipboardKey } from "../terminalKeys";
import { TerminalHighlighter } from "../terminalHighlight";
import { cursorLine, lineReader, markAnswer } from "../terminalScreen";
import { isDevice, LinePaste, pasteLines, pastePlan, type PasteConfirm, type PasteState } from "../safePaste";
import { confirmStep, DeviceWatch, type ConfirmStep, type Rollback, type WatchState } from "../deviceWatch";
import { readAddress, type Address } from "../address";
import Movable from "./Movable";
import CopyButton from "./CopyButton";
import LoginQuestions from "./LoginQuestions";
import PasswordPrompt from "./PasswordPrompt";
import { PasteDialog, PastePanel } from "./SafePaste";
import TerminalSearch from "./TerminalSearch";
import { api, errorText, isAppError, missingLogin, type AppError, type KeyExchange, type LoginQuestion, type MissingLogin, type Target, type TerminalEvent, type Tree, type TypedLogin } from "../api";

export type TabStatus = "connecting" | "connected" | "closed" | "error";

export interface TerminalPrefs {
  fontFamily: string;
  fontSize: number;
  scrollback: number;
  rightClickPaste: boolean;
  copyOnSelect: boolean;
  /** Colour prompts, commands, state words and addresses. */
  highlight: boolean;
  /** When a paste of several lines is shown first. */
  pasteConfirm: PasteConfirm;
  theme: ITheme;
  /** xterm.js minimum contrast ratio; 1 leaves colours alone. */
  minContrast: number;
}

const MIN_FONT = 8;
const MAX_FONT = 32;
/** Wheel travel for one step; a mouse notch is ~100, touchpads send many small deltas. */
const ZOOM_WHEEL_STEP = 50;
/** A view smaller than this is not on the screen yet, for example in a window that is still hidden. */
const MIN_VIEW_PX = 40;

/** Fit the terminal to its view. A size of a few characters would break every line and make programs draw for it. */
function fitTo(view: HTMLElement | null, fit: FitAddon | null) {
  if (view && view.offsetWidth >= MIN_VIEW_PX && view.offsetHeight >= MIN_VIEW_PX) fit?.fit();
}
/** Rest after which a selection is looked at. */
const SELECT_MS = 150;
/** What xterm answers by itself when a device asks for the cursor or the terminal type; no key. */
const REPORT = /^\x1b\[[?>]?[\d;]*[cRn]$/;

/**
 * What became of a command. Everything but `sent` means that nothing was sent:
 * `lines` = they would have run at once instead of only being written, `pager` =
 * the device waits at `---(more)---` and would take the letters as keys, `busy` =
 * a paste is being sent line by line.
 */
export type SendResult = "sent" | "lines" | "pager" | "closed" | "busy";

/** What the app can do with a connected terminal. */
export interface TerminalHandle {
  /** Send a command; `run` starts it. */
  send: (text: string, run: boolean) => SendResult;
  /**
   * Give the running terminal away: another view goes on with it, and closing this
   * one no longer ends the session. Until then this one keeps showing its last screen.
   */
  release: () => Promise<Handover>;
  /** Nobody took it: go on here. */
  resume: () => Promise<void>;
  /** A paste is being sent line by line: nothing else may be typed in between. */
  busy: () => boolean;
  /** What keeps the changes of a rollback at the prompt that waits now. */
  confirmStep: (rollback: Rollback) => ConfirmStep;
  /** Put the countdown of a device away. */
  dismissRollback: (device: string) => void;
}

interface Props {
  target: Target;
  /** Name and address, shown before text is pasted. */
  name?: string;
  /** Other tabs that get what is typed here. */
  mirrored?: number;
  /** Another number connects again, below the output that is there. */
  attempt: number;
  /** The port and its settings, for a tab on a serial port. */
  serial: string | null;
  /** A running terminal from another window to go on with; only read when the view opens. */
  handover?: Handover;
  visible: boolean;
  /** The active tab: the keyboard is for this terminal. In a split another one is visible too. */
  active: boolean;
  /** In front, with no dialog or menu over it: the search key is for this one. */
  exposed: boolean;
  prefs: TerminalPrefs;
  /** The tab's own choice about session logging; null = the setting decides. */
  log: boolean | null;
  onStatus: (status: TabStatus) => void;
  onSession: (sessionId: string | null) => void;
  /** Keystrokes typed into this terminal (used to mirror input in broadcast mode). */
  onInput?: (data: string) => void;
  /** The server offers SFTP (or the user forced it on); sent once per connection. */
  onSftpSupport?: (supported: boolean) => void;
  /** How the SSH server names itself; sent once per connection. */
  onServerId?: (id: string) => void;
  /** The terminal is ready for commands (null = no longer). */
  onHandle?: (handle: TerminalHandle | null) => void;
  /** The server only offers these outdated algorithms; sent once, before any output. */
  onWeakCrypto?: (algorithms: string[]) => void;
  /** How the encryption keys were agreed on; sent once per connection. */
  onKeyExchange?: (exchange: KeyExchange) => void;
  /** Session logging started (file path) or ended (null) by itself. */
  onLog?: (path: string | null) => void;
  /** Short warning for the app's notice bar (e.g. session log write failed). */
  onWarning?: (message: string) => void;
  /** A paste goes out line by line; null = none does. */
  onPaste?: (state: PasteState | null) => void;
  /** Changes on the device that are not final yet. */
  onWatch?: (state: WatchState) => void;
  /** The selected text is a MAC or IP address; null = it no longer is. */
  onAddress?: (address: Address | null) => void;
  /** Tree after a login typed at the prompt was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

/** The address a link really opens: host in ASCII, everything escaped. */
function realAddress(uri: string): string {
  try {
    return new URL(uri).href;
  } catch {
    return uri;
  }
}

export default function TerminalView({ target, name = "", mirrored = 0, attempt, serial, handover, visible, active, exposed, prefs, log, onStatus, onSession, onInput, onSftpSupport, onServerId, onHandle, onWeakCrypto, onKeyExchange, onLog, onWarning, onPaste, onWatch, onAddress, onTree }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const termRef = useRef<Terminal | null>(null);
  const highlighterRef = useRef<TerminalHighlighter | null>(null);
  /** The whole terminal as text, for another window. */
  const serializeRef = useRef<() => string>(() => "");
  const prefsRef = useRef(prefs);
  prefsRef.current = prefs;
  const callbacks = useRef({ onStatus, onSession, onInput, onSftpSupport, onServerId, onHandle, onWeakCrypto, onKeyExchange, onLog, onWarning, onPaste, onWatch, onAddress });
  callbacks.current = { onStatus, onSession, onInput, onSftpSupport, onServerId, onHandle, onWeakCrypto, onKeyExchange, onLog, onWarning, onPaste, onWatch, onAddress };
  const serialRef = useRef(serial !== null);
  serialRef.current = serial !== null;
  const activeRef = useRef(active);
  activeRef.current = active;
  const logRef = useRef(log);
  logRef.current = log;
  // Zoomed font size of this tab only; the setting stays the default (Ctrl+0).
  const fontSizeRef = useRef(handover?.fontSize ?? prefs.fontSize);
  const taken = useRef(handover ?? null);
  const [zoomHint, setZoomHint] = useState<{ size: number } | null>(null);
  useEffect(() => {
    if (!zoomHint) return;
    const timer = window.setTimeout(() => setZoomHint(null), 900);
    return () => window.clearTimeout(timer);
  }, [zoomHint]);
  /** Open search bar and the text it starts with. */
  const [search, setSearch] = useState<{ term: Terminal; query: string } | null>(null);
  /** Address of the link under the mouse. */
  const [link, setLink] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);
  /** Shown as an overlay, never written to the terminal buffer. */
  const [connecting, setConnecting] = useState(!handover);
  /** The serial port is open and the device has said nothing yet. */
  const [silent, setSilent] = useState(false);
  /** Why the connection could not be opened; a banner so it can be selected and copied. */
  const [failure, setFailure] = useState<string | null>(null);
  const [hostKey, setHostKey] = useState<AppError | null>(null);
  const [askLogin, setAskLogin] = useState<MissingLogin | null>(null);
  /** What the server asks while the login is running. */
  const [question, setQuestion] = useState<LoginQuestion | null>(null);
  /** The terminal asks for the password that is stored. */
  const [prompting, setPrompting] = useState(false);
  const sessionRef = useRef<string | null>(null);
  /** Typed at the prompt and not stored; kept until the connection is up or has failed. */
  const oneTimeLogin = useRef<TypedLogin | null>(null);
  const lastAttempt = useRef(attempt);
  /** Text that waits for the person's decision. */
  const [asking, setAsking] = useState<{ text: string; device: boolean; ready: boolean } | null>(null);
  /** The paste that goes out line by line. */
  const [pasting, setPasting] = useState<PasteState | null>(null);
  const pasteRef = useRef<{ run: LinePaste; state: PasteState | null } | null>(null);
  /** Starts sending line by line; set while a session is up. */
  const startLines = useRef<((text: string) => boolean) | null>(null);
  const watchRef = useRef<DeviceWatch | null>(null);
  const serverIdRef = useRef("");
  /** A screen that comes from another window is being drawn. */
  const drawing = useRef(false);
  /** Gives the lines that are complete to the watch. */
  const readLines = useRef<() => void>(() => undefined);
  const endPaste = useCallback(() => {
    pasteRef.current?.run.end();
    pasteRef.current = null;
    setPasting(null);
    callbacks.current.onPaste?.(null);
  }, []);
  /** Lines are on their way or stopped half-way. A finished paste only shows its note; that note goes away here. */
  const pasteBusy = useCallback((): boolean => {
    if (pasteRef.current?.state?.phase === "done") endPaste();
    return pasteRef.current !== null;
  }, [endPaste]);
  /** Every paste comes through here, by key, mouse or menu. True = it may go to the terminal as it is. */
  const takePaste = useCallback((term: Terminal, text: string): boolean => {
    if (pasteBusy()) {
      callbacks.current.onWarning?.(t("paste.busy"));
      return false;
    }
    const line = cursorLine(term);
    const device = serialRef.current || isDevice(line, serverIdRef.current);
    const plan = pastePlan(text, { confirm: prefsRef.current.pasteConfirm, device, shell: term.modes.bracketedPasteMode, fullScreen: term.buffer.active.type === "alternate" });
    if (plan === "paste") return true;
    if (plan === "one") term.paste(pasteLines(text)[0] ?? "");
    else setAsking({ text: text.replace(/\r\n?/g, "\n"), device, ready: waitingPrompt(line) !== null });
    return false;
  }, []);
  /** The terminal shows output of a session that was up. */
  const hasOutput = useRef(false);

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const p = prefsRef.current;
    const term = new Terminal({
      cursorBlink: true,
      fontFamily: p.fontFamily,
      fontSize: fontSizeRef.current,
      scrollback: p.scrollback,
      theme: p.theme,
      minimumContrastRatio: p.minContrast,
      allowProposedApi: true,
    });
    termRef.current = term;
    hasOutput.current = false;
    const fit = new FitAddon();
    fitRef.current = fit;
    term.loadAddon(fit);
    term.open(el);
    try {
      const webgl = new WebglAddon();
      webgl.onContextLoss(() => webgl.dispose());
      term.loadAddon(webgl);
    } catch {
      // GPU rendering unavailable: xterm falls back to the DOM renderer.
    }
    fitTo(el, fit);
    const serializer = new SerializeAddon();
    term.loadAddon(serializer);
    const modes = trackModes(term);
    serializeRef.current = () => serializer.serialize() + modes.restore();
    // The server decides what a link says: the address is shown before the click.
    const openLink = (e: MouseEvent, uri: string) => {
      if (e.ctrlKey || e.metaKey) void api.linkOpen(uri).catch(() => callbacks.current.onWarning?.(t("terminal.link_refused")));
    };
    const showLink = (_: MouseEvent, uri: string) => setLink(realAddress(uri));
    const hideLink = () => setLink(null);
    term.loadAddon(new WebLinksAddon(openLink, { hover: showLink, leave: hideLink }));
    term.options.linkHandler = { activate: openLink, hover: showLink, leave: hideLink };
    const highlighter = new TerminalHighlighter(term, p.highlight);
    highlighterRef.current = highlighter;

    // fit() changes cols/rows, and onResize below passes them on to the PTY.
    const setFontSize = (size: number) => {
      const next = Math.max(MIN_FONT, Math.min(MAX_FONT, size));
      if (next !== fontSizeRef.current) {
        fontSizeRef.current = next;
        term.options.fontSize = next;
        fitTo(el, fit);
      }
      setZoomHint({ size: next });
    };
    let travel = 0;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      // Stops the WebView's page zoom and xterm's own scrolling.
      e.preventDefault();
      e.stopPropagation();
      travel += e.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? e.deltaY : Math.sign(e.deltaY) * ZOOM_WHEEL_STEP;
      if (Math.abs(travel) < ZOOM_WHEEL_STEP) return;
      setFontSize(fontSizeRef.current - Math.sign(travel));
      travel = 0;
    };
    el.addEventListener("wheel", onWheel, { passive: false, capture: true });
    const copySelection = async (clear: boolean) => {
      const text = term.getSelection();
      if (!text) return;
      try {
        await navigator.clipboard.writeText(text);
        // The next Ctrl+C interrupts again, unless something else was selected meanwhile.
        if (clear && term.getSelection() === text) term.clearSelection();
      } catch {
        callbacks.current.onWarning?.(t("terminal.copy_failed"));
      }
    };
    /** Ctrl+C is still held down after it copied: its repeats must not interrupt. */
    let copyHeld = false;
    term.attachCustomKeyEventHandler((e) => {
      if (e.type === "keydown") {
        if (!e.repeat) copyHeld = false;
        const action = clipboardKey(e, term.hasSelection());
        // The WebView pastes by itself and xterm takes the paste event; the key just must not be sent as ^V.
        if (action === "paste") return false;
        if (action !== null || (copyHeld && e.ctrlKey && e.key.toLowerCase() === "c")) {
          e.preventDefault();
          if (action === "copy" && !e.repeat) {
            copyHeld = true;
            void copySelection(true);
          }
          return false;
        }
      }
      if (!e.ctrlKey || e.altKey || e.metaKey || !["+", "=", "-", "0"].includes(e.key)) return true;
      e.preventDefault();
      if (e.type === "keydown") {
        if (e.key === "0") setFontSize(prefsRef.current.fontSize);
        else setFontSize(fontSizeRef.current + (e.key === "-" ? -1 : 1));
      }
      return false;
    });

    // Before xterm sees it: the WebView's own paste (Ctrl+V, Shift+Insert, middle button).
    const onPasteEvent = (e: ClipboardEvent) => {
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (!text || takePaste(term, text)) return;
      e.preventDefault();
      e.stopPropagation();
    };
    el.addEventListener("paste", onPasteEvent, true);

    const watch = new DeviceWatch();
    watchRef.current = watch;
    let known = "";
    readLines.current = lineReader(term, (line) => watch.line(line, Date.now()));
    const parsedSub = term.onWriteParsed(() => {
      if (drawing.current) return;
      readLines.current();
      watch.cursor(cursorLine(term), Date.now());
      const state = watch.state();
      const text = JSON.stringify(state);
      if (text !== known) {
        known = text;
        callbacks.current.onWatch?.(state);
      }
      pasteRef.current?.run.parsed();
    });

    let selectTimer = 0;
    let shownAddress = "null";
    const selectSub = term.onSelectionChange(() => {
      window.clearTimeout(selectTimer);
      // Not at every step of the drag.
      selectTimer = window.setTimeout(() => {
        const address = readAddress(term.getSelection());
        const text = JSON.stringify(address);
        if (text !== shownAddress) callbacks.current.onAddress?.(address);
        shownAddress = text;
      }, SELECT_MS);
    });

    // Copy on select: once the button is up, wherever that happens, not at every step of the drag.
    let selecting = false;
    const onMouseDown = (e: MouseEvent) => {
      selecting = e.button === 0;
    };
    const onMouseUp = (e: MouseEvent) => {
      if (e.button !== 0 || !selecting) return;
      selecting = false;
      if (prefsRef.current.copyOnSelect) void copySelection(false);
    };
    el.addEventListener("mousedown", onMouseDown, true);
    window.addEventListener("mouseup", onMouseUp);
    const observer = new ResizeObserver(() => fitTo(el, fit));
    observer.observe(el);

    return () => {
      observer.disconnect();
      el.removeEventListener("wheel", onWheel, { capture: true });
      el.removeEventListener("mousedown", onMouseDown, true);
      el.removeEventListener("paste", onPasteEvent, true);
      window.clearTimeout(selectTimer);
      selectSub.dispose();
      parsedSub.dispose();
      watchRef.current = null;
      window.removeEventListener("mouseup", onMouseUp);
      setSearch(null);
      setLink(null);
      termRef.current = null;
      highlighterRef.current = null;
      highlighter.dispose();
      modes.dispose();
      term.dispose();
    };
  }, []);

  // One session. The terminal above outlives it, so its output stays after "Reconnect".
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    // A login typed for the last connection is not used again without asking.
    if (lastAttempt.current !== attempt) oneTimeLogin.current = null;
    lastAttempt.current = attempt;
    let disposed = false;
    let sessionId: string | null = null;
    /** The shell has ended: input and size changes would only fail. */
    let ended = false;
    /** Something has arrived. */
    let heard = false;
    let asked: string | null = null;
    /** Another view goes on with the session. */
    let released = false;
    let onHeld: (() => void) | null = null;
    const recent = new RecentOutput();
    const from = taken.current;
    taken.current = null;
    if (!from) callbacks.current.onStatus("connecting");
    setConnecting(!from);
    setFailure(null);
    setSilent(false);
    setHostKey(null);
    setAskLogin(null);

    const again = hasOutput.current;
    let begun = false;
    let endHistoryGuard: (() => void) | null = null;
    /** Before the first output: a failed attempt leaves no line. */
    const begin = () => {
      if (begun) return;
      begun = true;
      hasOutput.current = true;
      if (!again) return;
      const line = `──── ${t("terminal.reconnected", { time: new Date().toLocaleString(getLang()) })} ────`;
      endHistoryGuard = continueBelow(term, `\x1b[36m${line}\x1b[0m`);
    };
    const keySub = term.onKey(() => endHistoryGuard?.());

    /** Size the session was opened with. */
    let cols = term.cols;
    let rows = term.rows;
    const onEvent = (event: TerminalEvent) => {
      // Late output of a session that was replaced.
      if (disposed && event.type !== "loginQuestion" && event.type !== "logError") return;
      if (event.type === "data" || event.type === "weakCrypto" || event.type === "portLost" || event.type === "exit" || event.type === "closed") begin();
      if (event.type === "data") {
        heard = true;
        setSilent(false);
        const bytes = new Uint8Array(event.bytes);
        recent.add(bytes);
        term.write(bytes);
      } else if (event.type === "portLost") term.writeln(`\r\n\x1b[33m[${t("serial.lost", { error: event.error })}]\x1b[0m`);
      else if (event.type === "held") onHeld?.();
      else if (event.type === "sftpSupport") {
        if (!disposed) callbacks.current.onSftpSupport?.(event.supported);
      } else if (event.type === "serverId") {
        serverIdRef.current = event.id;
        if (!disposed) callbacks.current.onServerId?.(event.id);
      } else if (event.type === "loginQuestion") {
        asked = event.id;
        if (disposed) void api.terminalAnswer(event.id, null);
        else setQuestion(event);
      } else if (event.type === "weakCrypto") {
        term.writeln(`\x1b[33m[${t("terminal.weak_crypto", { algorithms: event.algorithms.join(", ") })}]\x1b[0m`);
        if (!disposed) callbacks.current.onWeakCrypto?.(event.algorithms);
      } else if (event.type === "keyExchange") {
        if (!disposed) callbacks.current.onKeyExchange?.({ algorithm: event.algorithm, postQuantum: event.postQuantum });
      } else if (event.type === "passwordPrompt") setPrompting(event.waiting);
      else if (event.type === "logStarted") {
        if (!disposed) callbacks.current.onLog?.(event.path);
      } else if (event.type === "logError") {
        if (!disposed) callbacks.current.onLog?.(null);
        callbacks.current.onWarning?.(t("log.failed", { error: event.error }));
      } else if (event.type === "exit") term.writeln(`\r\n\x1b[90m[${t("terminal.exit_code", { code: event.code })}]\x1b[0m`);
      else {
        ended = true;
        pasteRef.current?.run.hold("closed");
        setSilent(false);
        setPrompting(false);
        term.writeln(`\r\n\x1b[90m[${t("terminal.closed")}]\x1b[0m`);
        if (disposed) return;
        callbacks.current.onLog?.(null);
        callbacks.current.onStatus("closed");
      }
    };
    const connect = () => {
      ({ cols, rows } = term);
      return api.terminalOpen(target, cols, rows, logRef.current, oneTimeLogin.current, onEvent);
    };
    /** Go on with the session of another window. */
    const takeOver = async (old: Handover) => {
      begun = true;
      hasOutput.current = true;
      ended = old.ended;
      serverIdRef.current = old.serverId;
      // What was read on the old screen must not be read again: its times are over.
      watchRef.current?.load(old.watch);
      drawing.current = true;
      await drawHandover(term, old);
      drawing.current = false;
      readLines.current();
      if (disposed) return null;
      fitTo(host.current, fitRef.current);
      // The size the server knows; it is told the new one below.
      ({ cols, rows } = old);
      if (!ended) await api.terminalAttach(old.sessionId, onEvent);
      // Full-screen programs draw everything again when the size changes.
      if (!ended && term.buffer.active.type === "alternate" && term.cols === cols && term.rows === rows && rows > 2) {
        await api.terminalResize(old.sessionId, cols, rows - 1).catch(() => undefined);
        rows--;
      }
      return old.sessionId;
    };
    if (!again && !from) term.reset();
    // Not opened when the tab was closed or connected again in the meantime.
    (from ? takeOver(from) : again ? leaveOldSession(term).then(() => (disposed ? null : connect())) : connect())
      .then((id) => {
        if (id === null) return;
        if (disposed) {
          void api.sessionClose(id);
          return;
        }
        begin();
        sessionId = id;
        sessionRef.current = id;
        // The window or a panel may have changed the size during the login.
        if (term.cols !== cols || term.rows !== rows) void api.terminalResize(id, term.cols, term.rows).catch(() => undefined);
        setQuestion(null);
        oneTimeLogin.current = null;
        setConnecting(false);
        setSilent(!heard && !ended);
        callbacks.current.onSession(id);
        startLines.current = sendLines;
        callbacks.current.onHandle?.({
          send,
          release,
          resume,
          busy: () => !ended && pasteBusy(),
          confirmStep: (rollback) => confirmStep(rollback, cursorLine(term)),
          dismissRollback: (device) => {
            watchRef.current?.dismiss(device);
            if (watchRef.current) callbacks.current.onWatch?.(watchRef.current.state());
          },
        });
        // The shell may already have ended before its id arrived.
        callbacks.current.onStatus(ended ? "closed" : "connected");
        // The user may be typing into the other terminal of a split.
        if (activeRef.current) term.focus();
      })
      .catch((err) => {
        if (disposed) return;
        setConnecting(false);
        setQuestion(null);
        const missing = missingLogin(err);
        if (isAppError(err) && (err.code === "host_key_unknown" || err.code === "host_key_changed")) {
          term.writeln(`\x1b[33m${t("hostkey.waiting")}\x1b[0m`);
          setHostKey(err);
        } else if (missing) {
          setAskLogin(missing);
        } else {
          oneTimeLogin.current = null;
          setFailure(t("terminal.failed", { error: errorText(err) }));
        }
        callbacks.current.onStatus("error");
      });

    // Only to this terminal, also while typing is mirrored to other tabs.
    const send = (text: string, run: boolean): SendResult => {
      if (!sessionId || ended) return "closed";
      if (pasteBusy()) return "busy";
      const screen = term.buffer.active;
      if (waitsForKey(screen.getLine(screen.baseY + screen.cursorY)?.translateToString(true) ?? "", screen.type === "alternate")) {
        // The keys for the pager can be pressed right away.
        term.scrollToBottom();
        term.focus();
        return "pager";
      }
      const lines = text.replace(/\r\n?/g, "\n").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, "").replace(/\n+$/, "");
      const several = /[\n\t]/.test(lines);
      const bracketed = term.modes.bracketedPasteMode;
      if (!run && !bracketed && lines.includes("\n")) return "lines";
      // As a paste the shell takes all lines at once and a tab completes nothing.
      const typed = lines.replace(/\n/g, "\r");
      const data = several && bracketed ? `\x1b[200~${typed}\x1b[201~` : typed;
      void api.terminalWrite(sessionId, run ? `${data}\r` : data).catch((err) => callbacks.current.onWarning?.(errorText(err)));
      term.scrollToBottom();
      term.focus();
      return "sent";
    };

    const release = async (): Promise<Handover> => {
      const id = sessionId;
      if (!id) throw new Error(t("terminal.closed"));
      if (!ended) {
        const held = new Promise<void>((resolve) => (onHeld = resolve));
        await api.terminalHold(id);
        await held;
      }
      // Everything that has arrived is on the screen after this.
      await new Promise<void>((resolve) => term.write("", resolve));
      released = true;
      return {
        sessionId: id,
        ended,
        screen: serializeRef.current(),
        cols: term.cols,
        rows: term.rows,
        serverId: serverIdRef.current,
        watch: watchRef.current?.saved() ?? null,
        rest: ended ? [] : [...unfinished(recent.joined())],
        fontSize: fontSizeRef.current === prefsRef.current.fontSize ? null : fontSizeRef.current,
      };
    };
    const resume = async () => {
      if (!sessionId || disposed) return;
      released = false;
      if (!ended) await api.terminalAttach(sessionId, onEvent);
    };

    /** Line by line, each one after the prompt of the one before. False = no empty prompt waits. */
    const sendLines = (text: string): boolean => {
      const id = sessionId;
      if (!id || ended || pasteBusy()) return false;
      let answer = markAnswer(term);
      const run = new LinePaste(
        pasteLines(text),
        {
          view: () => answer.view(),
          send: (line) => {
            answer.dispose();
            answer = markAnswer(term);
            void api.terminalWrite(id, `${line}\r`).catch(() => run.hold("closed"));
          },
        },
        (state) => {
          if (pasteRef.current) pasteRef.current.state = state;
          setPasting(state);
          callbacks.current.onPaste?.(state);
        },
      );
      pasteRef.current = { run, state: null };
      if (!run.start()) {
        pasteRef.current = null;
        return false;
      }
      term.scrollToBottom();
      return true;
    };

    const dataSub = term.onData((data) => {
      if (pasteRef.current && !REPORT.test(data)) {
        const phase = pasteRef.current.state?.phase;
        if (phase === "waiting") {
          // A key in the middle of the lines would end up inside one of them. Only the interrupt goes through.
          pasteRef.current.run.hold("key");
          if (data !== "\x03") return;
        } else if (phase === "done") endPaste();
      }
      if (sessionId && !ended) void api.terminalWrite(sessionId, data).catch(() => undefined);
      callbacks.current.onInput?.(data);
    });
    const resizeSub = term.onResize(({ cols, rows }) => {
      if (sessionId && !ended) void api.terminalResize(sessionId, cols, rows).catch(() => undefined);
    });

    return () => {
      disposed = true;
      keySub.dispose();
      startLines.current = null;
      setAsking(null);
      if (pasteRef.current) endPaste();
      dataSub.dispose();
      resizeSub.dispose();
      if (from && !sessionId) {
        // Not taken over yet. React's development mode opens the view twice: the second one takes it.
        taken.current = from;
        window.setTimeout(() => taken.current === from && void api.sessionClose(from.sessionId));
      }
      if (released) callbacks.current.onHandle?.(null);
      else if (sessionId) {
        void api.sessionClose(sessionId);
        callbacks.current.onSession(null);
        callbacks.current.onHandle?.(null);
      }
      setQuestion(null);
      setPrompting(false);
      sessionRef.current = null;
      // A closed tab cancels its login; an answered question is gone already.
      if (asked && !sessionId) void api.terminalAnswer(asked, null).catch(() => undefined);
    };
  }, [target, attempt, retry]);

  // Apply preference changes to the live terminal without reconnecting.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    term.options.fontFamily = prefs.fontFamily;
    term.options.scrollback = prefs.scrollback;
    term.options.theme = prefs.theme;
    term.options.minimumContrastRatio = prefs.minContrast;
    highlighterRef.current?.refresh();
    fitTo(host.current, fitRef.current);
  }, [prefs.fontFamily, prefs.scrollback, prefs.theme, prefs.minContrast]);
  useEffect(() => highlighterRef.current?.setEnabled(prefs.highlight), [prefs.highlight]);
  // A new size in the settings replaces the tab's zoom.
  useEffect(() => {
    fontSizeRef.current = prefs.fontSize;
    if (!termRef.current) return;
    termRef.current.options.fontSize = prefs.fontSize;
    fitTo(host.current, fitRef.current);
  }, [prefs.fontSize]);

  function onContextMenu(e: React.MouseEvent) {
    if (!prefsRef.current.rightClickPaste) return;
    e.preventDefault();
    const term = termRef.current;
    navigator.clipboard
      .readText()
      .then((text) => {
        if (text && term && takePaste(term, text)) term.paste(text);
      })
      .catch(() => undefined);
  }

  useEffect(() => {
    if (visible) fitTo(host.current, fitRef.current);
  }, [visible]);

  // Before the terminal gets the key: Ctrl+Shift+F would reach the shell as Ctrl+F.
  useEffect(() => {
    if (!exposed) return;
    const onKey = (e: KeyboardEvent) => {
      const term = termRef.current;
      if (!term || !e.ctrlKey || !e.shiftKey || e.altKey || e.key.toLowerCase() !== "f") return;
      e.preventDefault();
      e.stopPropagation();
      const selected = term.getSelection();
      setSearch({ term, query: selected.includes("\n") ? "" : selected.slice(0, 200) });
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [exposed]);

  async function trust() {
    if (!hostKey?.host || hostKey.port === undefined || !hostKey.fingerprint) return;
    try {
      await api.trustHost(hostKey.host, hostKey.port, hostKey.fingerprint);
      setHostKey(null);
      setRetry((n) => n + 1);
    } catch (err) {
      setHostKey({ ...hostKey, message: errorText(err) });
    }
  }

  async function sendPassword() {
    if (!sessionRef.current) return;
    setPrompting(false);
    termRef.current?.focus();
    try {
      await api.terminalSendPassword(sessionRef.current);
    } catch (err) {
      onWarning?.(errorText(err));
    }
  }

  const changed = hostKey?.code === "host_key_changed";
  return (
    <div className="relative h-full w-full">
      {/* Padding on the wrapper: the fit addon counts the padding of its own host as usable rows. */}
      <div className="h-full w-full p-1" style={{ background: prefs.theme.background }} onContextMenu={onContextMenu}>
        <div ref={host} className="h-full w-full" />
      </div>
      {search && (
        <TerminalSearch
          term={search.term}
          start={search}
          active={active}
          onClose={() => {
            setSearch(null);
            search.term.focus();
          }}
        />
      )}
      {prompting && (
        <button
          type="button"
          data-send-password
          title={t("terminal.send_password_hint")}
          className="absolute bottom-3 right-6 z-10 rounded-md border border-sky-700 bg-slate-900 px-2.5 py-1 text-xs text-sky-200 shadow hover:bg-slate-800"
          onClick={() => void sendPassword()}
        >
          {t("terminal.send_password")}
        </button>
      )}
      {link && (
        <div className="pointer-events-none absolute bottom-0 left-0 z-10 max-w-[80%] truncate rounded-tr-md border border-slate-700 bg-slate-900 px-2 py-0.5 text-xs text-slate-300">
          {t("terminal.link_hint")} {link}
        </div>
      )}
      {asking && (
        <PasteDialog
          text={asking.text}
          device={asking.device}
          ready={asking.ready}
          name={name}
          mirrored={mirrored}
          onLines={(text) => {
            setAsking(null);
            if (!startLines.current?.(text)) onWarning?.(t("paste.not_ready"));
          }}
          onAll={(text) => {
            setAsking(null);
            termRef.current?.paste(text);
            termRef.current?.focus();
          }}
          onClose={() => {
            setAsking(null);
            termRef.current?.focus();
          }}
        />
      )}
      {pasting && (
        <PastePanel
          state={pasting}
          onResume={() => {
            const ok = pasteRef.current?.run.resume() ?? false;
            termRef.current?.focus();
            return ok;
          }}
          onForce={() => pasteRef.current?.run.force()}
          onPause={() => pasteRef.current?.run.hold("key")}
          onEnd={() => {
            endPaste();
            termRef.current?.focus();
          }}
        />
      )}
      {connecting && (
        <div role="status" className="pointer-events-none absolute left-1/2 top-3 z-10 flex -translate-x-1/2 items-center gap-2 rounded-full border border-slate-700 bg-slate-900 px-3 py-1 text-xs text-slate-300 shadow">
          <span className="h-3 w-3 animate-spin rounded-full border-2 border-slate-600 border-t-sky-400" />
          {t("terminal.connecting")}
        </div>
      )}
      {serial && silent && (
        <div role="status" className="pointer-events-none absolute inset-x-0 top-3 z-10 mx-auto w-fit max-w-[90%] rounded-lg border border-slate-700 bg-slate-900 px-3 py-1.5 text-center text-xs text-slate-300 shadow">
          {t("serial.silent", { port: serial })}
        </div>
      )}
      {failure && (
        <div role="alert" className="absolute inset-x-0 top-0 z-10 flex items-start gap-2 bg-red-950 px-3 py-1.5 text-sm text-red-300">
          <span className="mr-auto max-h-40 select-text overflow-auto whitespace-pre-wrap break-words">{failure}</span>
          <CopyButton text={failure} />
        </div>
      )}
      {zoomHint && (
        <div role="status" className="pointer-events-none absolute bottom-4 right-6 z-10 rounded-md border border-slate-700 bg-slate-900 px-2.5 py-1 text-sm text-slate-200 shadow">
          {zoomHint.size}px
        </div>
      )}
      {askLogin && (
        <div data-ask className="absolute inset-0 z-20 flex items-center justify-center bg-black/60">
          <PasswordPrompt
            target={target}
            missing={askLogin}
            focus={active}
            onTree={onTree}
            onDone={(oneTime) => {
              oneTimeLogin.current = oneTime;
              setAskLogin(null);
              setRetry((n) => n + 1);
            }}
          />
        </div>
      )}
      {question && (
        <div data-ask className="absolute inset-0 z-20 flex items-center justify-center bg-black/60">
          <LoginQuestions
            key={question.id}
            question={question}
            focus={active}
            onAnswer={(answers) => {
              setQuestion(null);
              void api.terminalAnswer(question.id, answers).catch((err) => onWarning?.(errorText(err)));
            }}
          />
        </div>
      )}
      {hostKey && (
        <div className="absolute inset-0 z-20 flex items-center justify-center bg-black/60">
          <Movable
            className={`w-[30rem] space-y-3 rounded-xl border p-6 text-sm ${
              changed ? "border-red-600 bg-red-950" : "border-slate-700 bg-slate-900"
            }`}
          >
            <h2 className={`text-base font-semibold ${changed ? "text-red-300" : ""}`}>
              {changed ? `⚠ ${t("hostkey.changed_title")}` : t("hostkey.new_title")}
            </h2>
            <p className="text-slate-300">
              {t(changed ? "hostkey.changed_text" : "hostkey.new_text", { addr: `${hostKey.host}:${hostKey.port}` })}
            </p>
            <code className="block break-all rounded bg-black/40 p-2 text-xs text-sky-300">{hostKey.fingerprint}</code>
            <div className="flex justify-end gap-2 pt-1">
              <button className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={() => setHostKey(null)}>
                {t("common.cancel")}
              </button>
              <button
                className={`rounded-md px-4 py-1.5 font-medium text-white ${
                  changed ? "bg-red-700 hover:bg-red-600" : "bg-sky-600 hover:bg-sky-500"
                }`}
                onClick={() => void trust()}
              >
                {t(changed ? "hostkey.accept_new" : "hostkey.trust")}
              </button>
            </div>
          </Movable>
        </div>
      )}
    </div>
  );
}
