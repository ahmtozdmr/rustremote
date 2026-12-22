import { useEffect, useRef, useState } from "react";
import { api, displayApi, errorText, isAppError, type DisplayInput, type RdpFileTransfer, type Target, type Tree } from "../api";
import { t } from "../i18n";
import CopyButton from "./CopyButton";
import RdpTransferBar, { useRdpTransfers } from "./RdpTransfers";
import { keysymFor, scancodeFor } from "../keymap";
import type { TabStatus } from "./TerminalView";

interface Props {
  tabKey: string;
  target: Target;
  visible: boolean;
  /** Reconnect attempts after an established session drops (0 = off). */
  reconnectAttempts: number;
  onStatus: (status: TabStatus) => void;
  onExternal: (program: string) => void;
  /** Offered when the server is too old for the embedded client. */
  onOpenMstsc?: () => void;
  /** Remote desktop size, on connect and whenever the server changes it. */
  onSize?: (w: number, h: number) => void;
  /** Tree after a password typed at the prompt was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

const BUTTONS = ["left", "middle", "right"] as const;

export default function DisplayView({ tabKey, target, visible, reconnectAttempts, onStatus, onExternal, onOpenMstsc, onSize, onTree }: Props) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const sessionRef = useRef<string | null>(null);
  const lastMove = useRef(0);
  const { items: copies, onTransfer, reset: resetCopies, cancel: cancelCopy } = useRdpTransfers(tabKey);
  const callbacks = useRef({ onStatus, onExternal, onSize });
  callbacks.current = { onStatus, onExternal, onSize };
  const [message, setMessage] = useState<string | null>(() => t("terminal.connecting"));
  /** `message` is a failure (shown with a copy button), not progress. */
  const [failed, setFailed] = useState(false);
  /** The failure is an old TLS version: offer mstsc.exe. */
  const [legacyTls, setLegacyTls] = useState(false);
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const retries = useRef(0);
  // Password prompt when the host has none stored; the typed value is passed
  // once to the next connect (or saved to the vault) and not kept in state.
  const [askPassword, setAskPassword] = useState(false);
  const [savePassword, setSavePassword] = useState(true);
  const [promptError, setPromptError] = useState<string | null>(null);
  const passwordInput = useRef<HTMLInputElement>(null);
  const oneTimePassword = useRef<string | undefined>(undefined);
  const maxRetries = useRef(reconnectAttempts);
  maxRetries.current = reconnectAttempts;

  useEffect(() => {
    const el = wrap.current;
    const cv = canvas.current;
    if (!el || !cv) return;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    let disposed = false;
    let established = false;
    let retryTimer: number | undefined;
    callbacks.current.onStatus("connecting");
    setFailed(false);
    setLegacyTls(false);

    /** Schedule a reconnect with exponential backoff if the session had been up. */
    const maybeReconnect = (why: string): boolean => {
      // Only sessions that were up (or a retry already in progress) reconnect;
      // a first connect failing (bad password, host down) is reported as is.
      if ((!established && retries.current === 0) || retries.current >= maxRetries.current) return false;
      retries.current += 1;
      const delay = 2000 * 2 ** (retries.current - 1);
      setMessage(t("display.reconnecting", { reason: why, n: retries.current, max: maxRetries.current }));
      callbacks.current.onStatus("connecting");
      retryTimer = window.setTimeout(() => setAttempt((a) => a + 1), delay);
      return true;
    };

    const onFrame = (data: ArrayBuffer) => {
      if (disposed) return;
      const view = new DataView(data);
      const kind = view.getUint8(0);
      const u16 = (i: number) => view.getUint16(1 + i * 2, true);
      if (kind === 1) {
        established = true;
        retries.current = 0;
        cv.width = u16(0);
        cv.height = u16(1);
        setSize({ w: cv.width, h: cv.height });
        callbacks.current.onSize?.(cv.width, cv.height);
        setMessage(null);
        callbacks.current.onStatus("connected");
      } else if (kind === 2) {
        const [x, y, w, h] = [u16(0), u16(1), u16(2), u16(3)];
        if (w === 0 || h === 0) return;
        const pixels = new Uint8ClampedArray(data, 9, w * h * 4);
        ctx.putImageData(new ImageData(pixels, w, h), x, y);
        setMessage(null);
      } else if (kind === 3) {
        const [sx, sy, dx, dy, w, h] = [u16(0), u16(1), u16(2), u16(3), u16(4), u16(5)];
        ctx.drawImage(cv, sx, sy, w, h, dx, dy, w, h);
      } else if (kind === 6) {
        onTransfer(JSON.parse(new TextDecoder().decode(new Uint8Array(data, 1))) as RdpFileTransfer);
      } else if (kind === 4) {
        resetCopies();
        const reason = new TextDecoder().decode(new Uint8Array(data, 1));
        if (maybeReconnect(t("display.dropped", { reason }))) return;
        setMessage(t("display.closed", { reason }));
        setFailed(true);
        callbacks.current.onStatus("closed");
      }
    };

    // Opened on the next tick: React StrictMode (dev) mounts, unmounts and
    // remounts at once, which otherwise starts a second RDP/VNC login that
    // kicks the first one off the same Windows session.
    const openTimer = window.setTimeout(() => {
      const rect = el.getBoundingClientRect();
      const password = oneTimePassword.current;
      oneTimePassword.current = undefined;
      displayApi
        .open(target, Math.floor(rect.width), Math.floor(rect.height), onFrame, password)
        .then((opened) => {
          if (opened.kind === "external") {
            callbacks.current.onExternal(opened.program);
            return;
          }
          if (disposed) {
            void api.sessionClose(opened.sessionId);
            return;
          }
          sessionRef.current = opened.sessionId;
          cv.focus();
        })
        .catch((err) => {
          if (disposed) return;
          if (isAppError(err) && err.code === "password_required") {
            setMessage(null);
            setAskPassword(true);
            callbacks.current.onStatus("error");
            return;
          }
          if (maybeReconnect(t("terminal.failed", { error: errorText(err) }))) return;
          const legacy = isAppError(err) && err.code === "rdp_legacy_tls";
          setLegacyTls(legacy);
          setMessage(legacy ? `${t("display.legacy_tls")}\n\n[${errorText(err)}]` : t("terminal.failed", { error: errorText(err) }));
          setFailed(true);
          callbacks.current.onStatus("error");
        });
    }, 0);

    return () => {
      disposed = true;
      window.clearTimeout(openTimer);
      window.clearTimeout(retryTimer);
      if (sessionRef.current) void api.sessionClose(sessionRef.current);
      sessionRef.current = null;
    };
  }, [target, attempt, onTransfer, resetCopies]);

  useEffect(() => {
    if (visible) canvas.current?.focus();
  }, [visible]);

  async function submitPassword(e: React.FormEvent) {
    e.preventDefault();
    const input = passwordInput.current;
    const value = input?.value ?? "";
    if (!value) return;
    setPromptError(null);
    try {
      if (savePassword && target.kind === "node") {
        const tree = await api.nodeSetPassword(target.id, value);
        onTree?.(tree);
      } else {
        oneTimePassword.current = value;
      }
    } catch (err) {
      setPromptError(errorText(err));
      return;
    }
    if (input) input.value = "";
    setAskPassword(false);
    setMessage(t("terminal.connecting"));
    setAttempt((a) => a + 1);
  }

  // Inputs are chained so a clipboard sync always reaches the session before
  // the Ctrl+V that follows it (separate invokes may otherwise race).
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  function send(event: DisplayInput) {
    const sid = sessionRef.current;
    if (!sid) return;
    queue.current = queue.current.then(() => displayApi.input(sid, event)).catch(() => undefined);
  }

  function point(e: React.MouseEvent | React.WheelEvent) {
    const cv = canvas.current;
    if (!cv) return { x: 0, y: 0 };
    const r = cv.getBoundingClientRect();
    const x = Math.round(((e.clientX - r.left) / r.width) * cv.width);
    const y = Math.round(((e.clientY - r.top) / r.height) * cv.height);
    return { x: Math.max(0, Math.min(cv.width - 1, x)), y: Math.max(0, Math.min(cv.height - 1, y)) };
  }

  function onMove(e: React.MouseEvent) {
    const now = performance.now();
    if (now - lastMove.current < 16 && e.buttons === 0) return;
    lastMove.current = now;
    send({ type: "move", ...point(e), buttons: e.buttons });
  }

  function onButton(e: React.MouseEvent, pressed: boolean) {
    e.preventDefault();
    const button = BUTTONS[e.button];
    if (!button) return;
    canvas.current?.focus();
    send({ type: "button", ...point(e), button, pressed, buttons: e.buttons });
  }

  function onKey(e: React.KeyboardEvent, pressed: boolean) {
    e.preventDefault();
    const native = e.nativeEvent;
    const [scancode, extended] = scancodeFor(native.code);
    // Ctrl+V / Ctrl+Insert-style paste: make sure the remote has our latest text.
    if (pressed && (e.ctrlKey || e.metaKey) && native.code === "KeyV") send({ type: "clipboardSync" });
    send({ type: "key", scancode, extended, keysym: keysymFor(native), pressed });
  }

  return (
    <div ref={wrap} className="flex h-full w-full items-center justify-center overflow-hidden bg-black">
      <canvas
        ref={canvas}
        tabIndex={0}
        className={`max-h-full max-w-full object-contain outline-none ${size ? "" : "hidden"}`}
        style={{ imageRendering: "auto", cursor: "default" }}
        onMouseMove={onMove}
        onMouseDown={(e) => onButton(e, true)}
        onMouseUp={(e) => onButton(e, false)}
        onContextMenu={(e) => e.preventDefault()}
        onWheel={(e) => send({ type: "wheel", ...point(e), delta: e.deltaY < 0 ? 1 : -1 })}
        onFocus={() => send({ type: "clipboardSync" })}
        onKeyDown={(e) => onKey(e, true)}
        onKeyUp={(e) => onKey(e, false)}
      />
      <RdpTransferBar items={copies} onCancel={cancelCopy} />
      {message && (
        <div role={failed ? "alert" : "status"} className={`absolute max-w-[90%] text-sm text-slate-400 ${legacyTls ? "w-[34rem] rounded-lg border border-slate-700 bg-slate-900 p-4" : ""}`}>
          <div className="flex items-start gap-2">
            <p className="max-h-60 select-text overflow-auto whitespace-pre-wrap break-words">{message}</p>
            {failed && <CopyButton text={message} />}
          </div>
          {legacyTls && onOpenMstsc && (
            <button type="button" className="mt-3 rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500" onClick={onOpenMstsc}>
              {t("display.open_mstsc")}
            </button>
          )}
        </div>
      )}
      {askPassword && (
        <form onSubmit={submitPassword} className="absolute w-80 space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm shadow-xl">
          <p className="text-slate-300">{t("display.password_required")}</p>
          <input
            ref={passwordInput}
            type="password"
            autoFocus
            autoComplete="off"
            placeholder={t("display.password")}
            className="w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 outline-none focus:border-sky-500"
          />
          {target.kind === "node" && (
            <label className="flex items-center gap-2 text-xs text-slate-400">
              <input type="checkbox" checked={savePassword} onChange={(e) => setSavePassword(e.target.checked)} />
              {t("display.save_password")}
            </label>
          )}
          {promptError && <p className="text-xs text-red-400">{promptError}</p>}
          <button type="submit" className="w-full rounded-md bg-sky-600 py-1.5 font-medium text-white hover:bg-sky-500">
            {t("display.connect")}
          </button>
        </form>
      )}
    </div>
  );
}
