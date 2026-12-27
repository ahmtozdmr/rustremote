import { useEffect, useRef, useState } from "react";
import { errorText, missingLogin, nativeRdpApi, type MissingLogin, type MstscEvent, type Target, type Tree, type TypedLogin } from "../api";
import { t } from "../i18n";
import { endCode, endTextKey, isFailure, menuAreas, placementOf, type NativeEnd } from "../nativeRdp";
import CopyButton from "./CopyButton";
import PasswordPrompt from "./PasswordPrompt";
import RdpFailure from "./RdpFailure";
import type { TabStatus } from "./TerminalView";

interface Props {
  target: Target;
  /** Tab is active and no dialog covers the content area. */
  exposed: boolean;
  /** A menu or list of the page is open; it is shown through a hole in the native window. */
  menuOpen: boolean;
  onStatus: (status: TabStatus) => void;
  /** The user signed out or disconnected inside the remote desktop. */
  onSignedOut: () => void;
  onOpenMstsc?: () => void;
  /** Remote desktop size, on connect and whenever it changes. */
  onSize?: (w: number, h: number) => void;
  /** Tree after a password typed at the prompt was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

/** Wait this long after the last size change before asking the server for a new desktop size. */
const FIT_DELAY_MS = 400;

/**
 * RDP tab drawn by the Windows RDP control (mstscax): a native child window
 * placed over this element. It is always above the page, so it is shown only
 * while the session is up and no dialog has to appear over it. Menus get a hole
 * in the window instead, so the picture stays.
 * Credentials stay in Rust; this component syncs geometry and shows the state.
 */
export default function NativeRdp({ target, exposed, menuOpen, onStatus, onSignedOut, onOpenMstsc, onSize, onTree }: Props) {
  const area = useRef<HTMLDivElement>(null);
  const idRef = useRef<string | null>(null);
  const callbacks = useRef({ onStatus, onSignedOut, onSize });
  callbacks.current = { onStatus, onSignedOut, onSize };
  const [attempt, setAttempt] = useState(0);
  const [up, setUp] = useState(false);
  /** Windows asks about the certificate; its window can be behind others. */
  const [asked, setAsked] = useState(false);
  const [end, setEnd] = useState<NativeEnd | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [askLogin, setAskLogin] = useState<MissingLogin | null>(null);
  const oneTimeLogin = useRef<TypedLogin | null>(null);
  const shown = exposed && up;
  const shownRef = useRef(shown);
  shownRef.current = shown;

  const placement = () => placementOf(area.current?.getBoundingClientRect(), window.devicePixelRatio, shownRef.current);

  // One connection per attempt. A retry replaces the old window in one step.
  useEffect(() => {
    let current = true;
    setUp(false);
    setAsked(false);
    setEnd(null);
    setError(null);
    callbacks.current.onStatus("connecting");
    const onEvent = (event: MstscEvent) => {
      if (!current) return;
      if (event.type === "connected") {
        setUp(true);
        callbacks.current.onStatus("connected");
      } else if (event.type === "certificate_question") {
        setAsked(event.open);
      } else if (event.type === "desktop_size") {
        callbacks.current.onSize?.(event.width, event.height);
      } else if (event.type === "disconnected" || event.type === "fatal_error") {
        const ended: NativeEnd = event.type === "disconnected" ? event : { type: "fatal", code: event.code };
        setUp(false);
        if (event.type === "disconnected" && event.kind === "signed_out") return callbacks.current.onSignedOut();
        setEnd(ended);
        callbacks.current.onStatus(isFailure(ended) ? "error" : "closed");
      }
    };
    // Next tick: React StrictMode (dev) mounts twice, and two logons would kick each other out.
    const timer = window.setTimeout(() => {
      const login = oneTimeLogin.current;
      oneTimeLogin.current = null;
      const old = idRef.current;
      idRef.current = null;
      const opening = old ? nativeRdpApi.reconnect(old, target, placement(), onEvent, login) : nativeRdpApi.open(target, placement(), onEvent, login);
      opening
        .then((opened) => {
          if (!current) {
            void nativeRdpApi.close(opened.id).catch(() => undefined);
            return;
          }
          idRef.current = opened.id;
          // The session may have come up before its id arrived.
          if (shownRef.current) void nativeRdpApi.setVisible(opened.id, true, true).catch(() => undefined);
          callbacks.current.onSize?.(opened.width, opened.height);
        })
        .catch((err) => {
          if (!current) return;
          const missing = missingLogin(err);
          if (missing) {
            setAskLogin(missing);
          } else {
            setError(errorText(err));
          }
          callbacks.current.onStatus("error");
        });
    }, 0);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
    // The tab's target never changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt]);

  // The window goes away with the tab.
  useEffect(
    () => () => {
      const id = idRef.current;
      idRef.current = null;
      if (id) void nativeRdpApi.close(id).catch(() => undefined);
    },
    [],
  );

  // Keep the native window on the element; ask for a matching desktop once resizing has settled.
  useEffect(() => {
    let frame = 0;
    let fitTimer: number | undefined;
    const send = (fit: boolean) => {
      const id = idRef.current;
      if (!id) return;
      void nativeRdpApi
        .resize(id, placement(), fit)
        .then((size) => size && callbacks.current.onSize?.(size[0], size[1]))
        .catch(() => undefined);
    };
    const sync = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => send(false));
      window.clearTimeout(fitTimer);
      fitTimer = window.setTimeout(() => send(true), FIT_DELAY_MS);
    };
    const observer = new ResizeObserver(sync);
    if (area.current) observer.observe(area.current);
    window.addEventListener("resize", sync);
    return () => {
      cancelAnimationFrame(frame);
      window.clearTimeout(fitTimer);
      observer.disconnect();
      window.removeEventListener("resize", sync);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Hide at once when something covers the tab; show (and hand over the keyboard) when it is free again.
  useEffect(() => {
    const id = idRef.current;
    if (!id) return;
    const moved = shown ? nativeRdpApi.resize(id, placement(), false) : Promise.resolve(null);
    void moved.then(() => nativeRdpApi.setVisible(id, shown, shown && !menuOpen)).catch(() => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown]);

  // Follow the open menus frame by frame: they move into the window after they open, and submenus come and go.
  useEffect(() => {
    const id = idRef.current;
    if (!id || !shown || !menuOpen) return;
    let frame = 0;
    let sent = "[]";
    const send = (holes: ReturnType<typeof menuAreas>) => void nativeRdpApi.setHoles(id, holes, window.devicePixelRatio).catch(() => undefined);
    const follow = () => {
      const holes = menuAreas(document.querySelectorAll("[data-over-native]"));
      const key = JSON.stringify(holes);
      if (key !== sent) {
        sent = key;
        send(holes);
      }
      frame = requestAnimationFrame(follow);
    };
    follow();
    return () => {
      cancelAnimationFrame(frame);
      send([]);
      // The menu had the keyboard; hand it back unless the tab was left or closed meanwhile.
      if (shownRef.current && idRef.current === id) void nativeRdpApi.setVisible(id, true, true).catch(() => undefined);
    };
  }, [shown, menuOpen]);

  const retry = () => setAttempt((a) => a + 1);
  const problem = end?.type === "disconnected" && isFailure(end) ? end : null;
  const failure = error ?? (end ? `${t(endTextKey(end))} (${t("mstsc.code", { code: endCode(end) })})` : null);
  const failed = error !== null || (end !== null && isFailure(end));

  const buttons = (
    <>
      {onOpenMstsc && (
        <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onOpenMstsc}>
          {t("tabmenu.mstsc")}
        </button>
      )}
      <button type="button" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500" onClick={retry}>
        {t("tabmenu.reconnect")}
      </button>
    </>
  );

  return (
    <div ref={area} className="flex h-full w-full items-center justify-center overflow-hidden bg-black">
      {!up && !failure && !askLogin && (
        <p role="status" className="max-w-[34rem] p-4 text-center text-sm text-slate-400">
          {t(asked ? "mstsc.certificate_question" : "terminal.connecting")}
        </p>
      )}
      {problem && !askLogin && (
        <RdpFailure
          kind={problem.kind}
          detail={[t("mstsc.code", { code: problem.reason }), problem.text && t("rdperr.windows", { text: problem.text })].filter(Boolean).join("\n")}
        >
          {buttons}
        </RdpFailure>
      )}
      {failure && !problem && !askLogin && (
        <div role={failed ? "alert" : "status"} className="m-4 w-[34rem] max-w-[90%] space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm text-slate-300">
          <p className="font-semibold">{failed ? t("mstsc.failed") : t("mstsc.ended")}</p>
          <div className="flex items-start gap-2">
            <p className="max-h-40 flex-1 select-text overflow-auto whitespace-pre-wrap break-words text-slate-400">{failure}</p>
            <CopyButton text={failure} />
          </div>
          <div className="flex flex-wrap justify-end gap-2">{buttons}</div>
        </div>
      )}
      {askLogin && (
        <PasswordPrompt
          target={target}
          missing={askLogin}
          onTree={onTree}
          onDone={(oneTime) => {
            oneTimeLogin.current = oneTime;
            setAskLogin(null);
            retry();
          }}
        />
      )}
    </div>
  );
}
