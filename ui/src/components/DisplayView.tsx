import { useEffect, useRef, useState } from "react";
import { api, displayApi, errorText, isAppError, missingLogin, type AppError, type DisconnectKind, type DisplayInput, type MissingLogin, type RdpFilesGone, type RdpFileTransfer, type RdpMode, type Target, type Tree, type TypedLogin } from "../api";
import { t } from "../i18n";
import CopyButton from "./CopyButton";
import NativeRdp from "./NativeRdp";
import PasswordPrompt from "./PasswordPrompt";
import RdpFailure from "./RdpFailure";
import { mayRetry, otherModeHelps, withoutNlaHelps } from "../rdpProblem";
import { whenUnlocked } from "../lockState";
import { isMac } from "../mac";
import { useNativeRdp } from "../platform";
import ServerIdentityPrompt, { asksForTrust } from "./ServerIdentityPrompt";
import RdpTransferBar, { useRdpTransfers } from "./RdpTransfers";
import { keysymFor, scancodeFor } from "../keymap";
import type { TabStatus } from "./TerminalView";

interface Props {
  tabKey: string;
  target: Target;
  visible: boolean;
  /** `visible`, and no dialog covers the content area. */
  exposed: boolean;
  /** A menu or list of the page is open. */
  menuOpen: boolean;
  /** Reconnect attempts after an established session drops (0 = off). */
  reconnectAttempts: number;
  /** RDP has explanations of its own for a lost session. */
  rdp: boolean;
  onStatus: (status: TabStatus) => void;
  onExternal: (program: string) => void;
  /** The user signed out or disconnected inside the remote desktop. */
  onSignedOut: () => void;
  /** RDP mode chosen for this tab from the menu; the host's saved mode otherwise. */
  rdpMode?: RdpMode;
  /** Offered when the server is too old for the embedded client. */
  onOpenMstsc?: () => void;
  /** The Windows RDP control connected after the built-in client could not talk to the server. */
  onNativeWorked?: () => void;
  /** The session came up without NLA, and the person wants to keep that. Missing: the host cannot be changed. */
  onKeepWithoutNla?: () => void;
  /** Remote desktop size, on connect and whenever the server changes it. */
  onSize?: (w: number, h: number) => void;
  /** Tree after a password typed at the prompt was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

const BUTTONS = ["left", "middle", "right"] as const;

export default function DisplayView({ tabKey, target, visible, exposed, menuOpen, reconnectAttempts, rdp, rdpMode, onStatus, onExternal, onSignedOut, onOpenMstsc, onNativeWorked, onKeepWithoutNla, onSize, onTree }: Props) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const sessionRef = useRef<string | null>(null);
  const lastMove = useRef(0);
  const { items: copies, onTransfer, reset: resetCopies, cancel: cancelCopy } = useRdpTransfers(tabKey);
  const callbacks = useRef({ onStatus, onExternal, onSignedOut, onSize, onKeepWithoutNla });
  callbacks.current = { onStatus, onExternal, onSignedOut, onSize, onKeepWithoutNla };
  const [message, setMessage] = useState<string | null>(() => t("terminal.connecting"));
  /** `message` is a failure (shown with a copy button), not progress. */
  const [failed, setFailed] = useState(false);
  /** The built-in client cannot talk to this server: offer Windows' own RDP. */
  const [legacyTls, setLegacyTls] = useState(false);
  /** Why the connection failed, with an explanation of its own; replaces `message`. */
  const [problem, setProblem] = useState<{ kind: DisconnectKind; detail: string; /** Without NLA it did not work either. */ final?: boolean } | null>(null);
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const retries = useRef(0);
  // Login prompt when the host has none stored; what was typed is passed
  // once to the next connect (or saved to the vault) and not kept in state.
  const [askLogin, setAskLogin] = useState<MissingLogin | null>(null);
  /** The server's certificate is new or has changed: the person decides. */
  const [certificate, setCertificate] = useState<AppError | null>(null);
  const [trustProblem, setTrustProblem] = useState<string | null>(null);
  /** The tab is drawn by the Windows RDP control instead of the canvas. */
  const [native, setNative] = useState(false);
  const nativeAvailable = useNativeRdp();
  /** `native` was picked on the error screen, and no connection has come up yet. */
  const nativeChosen = useRef(false);
  /** NLA has failed and the person connects without it; `why` is what NLA had said. */
  const withoutNla = useRef<{ why: { kind: DisconnectKind; detail: string } } | null>(null);
  const [keepWithoutNla, setKeepWithoutNla] = useState(false);
  const keep = useRef(false);
  keep.current = keepWithoutNla;
  /** Something about the shared clipboard of VNC, for a few seconds. */
  const [notice, setNotice] = useState<{ text: string } | null>(null);
  const oneTimeLogin = useRef<TypedLogin | null>(null);
  const onScreen = useRef(visible);
  const maxRetries = useRef(reconnectAttempts);
  maxRetries.current = reconnectAttempts;

  useEffect(() => {
    const el = wrap.current;
    const cv = canvas.current;
    if (native || !el || !cv) return;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    let disposed = false;
    let established = false;
    let ended = false;
    let retryTimer: number | undefined;
    let stopWaiting: (() => void) | undefined;
    callbacks.current.onStatus("connecting");
    setFailed(false);
    setLegacyTls(false);
    setProblem(null);

    /** Schedule a reconnect with exponential backoff if the session had been up. */
    const maybeReconnect = (why: string): boolean => {
      // Only sessions that were up (or a retry already in progress) reconnect;
      // a first connect failing (bad password, host down) is reported as is.
      if ((!established && retries.current === 0) || retries.current >= maxRetries.current) return false;
      retries.current += 1;
      const delay = 2000 * 2 ** (retries.current - 1);
      setMessage(t("display.reconnecting", { reason: why, n: retries.current, max: maxRetries.current }));
      callbacks.current.onStatus("connecting");
      // Not while the vault is locked: it has the login.
      retryTimer = window.setTimeout(() => (stopWaiting = whenUnlocked(() => setAttempt((a) => a + 1))), delay);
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
        if (withoutNla.current && keep.current) {
          setKeepWithoutNla(false);
          callbacks.current.onKeepWithoutNla?.();
        }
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
        onTransfer(JSON.parse(new TextDecoder().decode(new Uint8Array(data, 1))) as RdpFileTransfer | RdpFilesGone);
      } else if (kind === 7) {
        setNotice({ text: t(u16(0) === 1 ? "display.clipboard_simplified" : "display.clipboard_too_long") });
      } else if (kind === 4) {
        // Nothing may be sent to it any more: it would only fail.
        ended = true;
        if (sessionRef.current) void api.sessionClose(sessionRef.current);
        sessionRef.current = null;
        resetCopies();
        const [end, reason] = [u16(0), new TextDecoder().decode(new Uint8Array(data, 3))];
        if (end === 2) return callbacks.current.onSignedOut();
        // Connecting again after the server ended it would throw out whoever took over the session.
        if (end !== 1 && maybeReconnect(rdp ? t("rdperr.connection_lost.title") : t("display.dropped", { reason }))) return;
        if (end !== 1 && rdp) {
          setMessage(null);
          setProblem({ kind: "connection_lost", detail: reason });
          callbacks.current.onStatus("closed");
          return;
        }
        setMessage(end === 1 ? `${t("mstsc.reason.by_server")}\n\n${reason}` : t("display.closed", { reason }));
        setFailed(true);
        callbacks.current.onStatus("closed");
      }
    };

    // Opened on the next tick: React StrictMode (dev) mounts, unmounts and
    // remounts at once, which otherwise starts a second RDP/VNC login that
    // kicks the first one off the same Windows session.
    const openTimer = window.setTimeout(() => {
      const rect = el.getBoundingClientRect();
      const login = oneTimeLogin.current;
      oneTimeLogin.current = null;
      displayApi
        .open(target, Math.floor(rect.width), Math.floor(rect.height), onFrame, login, rdpMode, withoutNla.current !== null)
        .then((opened) => {
          if (opened.kind === "external") {
            callbacks.current.onExternal(opened.program);
            return;
          }
          if (opened.kind === "native") {
            if (!disposed) setNative(true);
            return;
          }
          if (disposed || ended) {
            void api.sessionClose(opened.sessionId);
            return;
          }
          sessionRef.current = opened.sessionId;
          send({ type: "shown", shown: onScreen.current });
          cv.focus();
        })
        .catch((err) => {
          if (disposed) return;
          const missing = missingLogin(err);
          if (missing) {
            setMessage(null);
            setAskLogin(missing);
            callbacks.current.onStatus("error");
            return;
          }
          // Never retried on its own.
          if (isAppError(err) && asksForTrust(err.code)) {
            setMessage(null);
            setTrustProblem(null);
            setCertificate(err);
            callbacks.current.onStatus("error");
            return;
          }
          const kind = isAppError(err) ? err.rdpProblem : null;
          if (mayRetry(kind) && maybeReconnect(kind ? t(`rdperr.${kind}.title`) : t("terminal.failed", { error: errorText(err) }))) return;
          if (kind) {
            const first = withoutNla.current?.why;
            withoutNla.current = null;
            setMessage(null);
            // It insists on NLA: what NLA had said is still the problem.
            setProblem(first && kind === "nla_required" ? { kind: first.kind, detail: `${first.detail}\n${errorText(err)}`, final: true } : { kind, detail: errorText(err) });
            callbacks.current.onStatus("error");
            return;
          }
          const code = isAppError(err) ? err.code : "";
          const hint = code === "rdp_legacy_tls" ? t("display.legacy_tls") : code === "rdp_standard_security" ? t("display.standard_security") : null;
          setLegacyTls(hint !== null);
          setMessage(hint ? `${hint}\n\n[${errorText(err)}]` : t("terminal.failed", { error: errorText(err) }));
          setFailed(true);
          callbacks.current.onStatus("error");
        });
    }, 0);

    return () => {
      disposed = true;
      window.clearTimeout(openTimer);
      window.clearTimeout(retryTimer);
      stopWaiting?.();
      if (sessionRef.current) void api.sessionClose(sessionRef.current);
      sessionRef.current = null;
    };
  }, [target, attempt, native, rdp, rdpMode, onTransfer, resetCopies]);

  // The server hears of what is copied here only while its tab is on the screen.
  useEffect(() => {
    onScreen.current = visible;
    send({ type: "shown", shown: visible });
    if (visible) canvas.current?.focus();
  }, [visible]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 8000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  function loginGiven(oneTime: TypedLogin | null) {
    oneTimeLogin.current = oneTime;
    setAskLogin(null);
    setMessage(t("terminal.connecting"));
    setAttempt((n) => n + 1);
  }

  async function trust() {
    if (!certificate?.host || certificate.port === undefined || !certificate.fingerprint) return;
    try {
      await displayApi.trustCertificate(certificate.host, certificate.port, certificate.fingerprint);
      setCertificate(null);
      setMessage(t("terminal.connecting"));
      setAttempt((n) => n + 1);
    } catch (err) {
      setTrustProblem(errorText(err));
    }
  }

  function refuse() {
    setCertificate(null);
    setMessage(t("rdpcert.refused"));
    setFailed(true);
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
    if (pressed && (e.ctrlKey || e.metaKey) && native.code === "KeyV") send({ type: "clipboardSync", paste: true });
    send({ type: "key", scancode, extended, keysym: keysymFor(native), pressed });
    // macOS does not tell when a key is released while Command is held.
    if (isMac && pressed && e.metaKey && !/^(Meta|Shift|Control|Alt)/.test(native.code)) send({ type: "key", scancode, extended, keysym: keysymFor(native), pressed: false });
  }

  if (native) {
    const nativeStatus = (status: TabStatus) => {
      onStatus(status);
      if (status !== "connected" || !nativeChosen.current) return;
      nativeChosen.current = false;
      onNativeWorked?.();
    };
    return <NativeRdp target={target} exposed={exposed} menuOpen={menuOpen} onStatus={nativeStatus} onSignedOut={onSignedOut} onOpenMstsc={onOpenMstsc} onSize={onSize} onTree={onTree} />;
  }

  const otherModes = (
    <>
      {nativeAvailable && (
        <button
          type="button"
          className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500"
          onClick={() => {
            nativeChosen.current = true;
            setNative(true);
          }}
        >
          {t("display.open_native")}
        </button>
      )}
      {onOpenMstsc && (
        <button
          type="button"
          className={`rounded-md px-4 py-1.5 font-medium text-white ${nativeAvailable ? "bg-slate-700 hover:bg-slate-600" : "bg-sky-600 hover:bg-sky-500"}`}
          onClick={onOpenMstsc}
        >
          {t("tabmenu.mstsc")}
        </button>
      )}
    </>
  );

  return (
    <div ref={wrap} className="relative flex h-full w-full items-center justify-center overflow-hidden bg-black">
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
        onFocus={() => send({ type: "clipboardSync", paste: false })}
        onKeyDown={(e) => onKey(e, true)}
        onKeyUp={(e) => onKey(e, false)}
      />
      <RdpTransferBar items={copies} onCancel={cancelCopy} />
      {notice && (
        <p role="status" className="pointer-events-none absolute bottom-3 max-w-[90%] rounded-md border border-amber-700 bg-slate-900 px-3 py-2 text-xs text-amber-300">
          {notice.text}
        </p>
      )}
      {message && (
        <div role={failed ? "alert" : "status"} className={`absolute max-w-[90%] text-sm text-slate-400 ${legacyTls ? "w-[34rem] rounded-lg border border-slate-700 bg-slate-900 p-4" : ""}`}>
          <div className="flex items-start gap-2">
            <p className="max-h-60 select-text overflow-auto whitespace-pre-wrap break-words">{message}</p>
            {failed && <CopyButton text={message} />}
          </div>
          {legacyTls && (
            <div className="mt-3 flex flex-wrap gap-2">
              {otherModes}
              {nativeAvailable && target.kind === "node" && <p className="w-full text-xs text-slate-500">{t("display.native_remember")}</p>}
            </div>
          )}
        </div>
      )}
      {problem && !askLogin && (
        // Over the last picture of a session that was up.
        <div className="absolute inset-0 flex items-center justify-center">
          <RdpFailure kind={problem.kind} detail={problem.detail}>
            {otherModeHelps(problem.kind) && otherModes}
            <button
              type="button"
              className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500"
              onClick={() => {
                setProblem(null);
                setMessage(t("terminal.connecting"));
                setAttempt((n) => n + 1);
              }}
            >
              {t("tabmenu.reconnect")}
            </button>
            {withoutNlaHelps(problem.kind) && !problem.final && (
              <>
                <button
                  type="button"
                  data-without-nla
                  className="rounded-md bg-slate-700 px-4 py-1.5 font-medium text-white hover:bg-slate-600"
                  onClick={() => {
                    withoutNla.current = { why: problem };
                    setProblem(null);
                    setMessage(t("terminal.connecting"));
                    setAttempt((n) => n + 1);
                  }}
                >
                  {t("display.without_nla")}
                </button>
                <div className="w-full space-y-1 text-xs text-slate-400">
                  <p>{t("display.without_nla_hint")}</p>
                  {onKeepWithoutNla && (
                    <label className="flex items-center gap-1.5">
                      <input type="checkbox" checked={keepWithoutNla} onChange={(e) => setKeepWithoutNla(e.target.checked)} />
                      {t("display.without_nla_keep")}
                    </label>
                  )}
                </div>
              </>
            )}
          </RdpFailure>
        </div>
      )}
      {certificate && <ServerIdentityPrompt error={certificate} problem={trustProblem} onTrust={() => void trust()} onCancel={refuse} />}
      {askLogin && <PasswordPrompt target={target} missing={askLogin} onTree={onTree} onDone={loginGiven} />}
    </div>
  );
}
