import { t } from "../i18n";
import CopyButton from "./CopyButton";
import { useEffect, useRef, useState } from "react";
import { api, errorText, missingLogin, type MissingLogin, type Target, type Tree, type TypedLogin, type WebTabOpened } from "../api";
import { menuAreas } from "../nativeRdp";
import PasswordPrompt from "./PasswordPrompt";
import type { TabStatus } from "./TerminalView";

interface Props {
  target: Target;
  /** Tab is active and nothing covers the content area. On Windows an open menu does not count. */
  visible: boolean;
  /** A menu or list of the page is open; it is shown through a hole in the web tab. */
  menuOpen: boolean;
  onStatus: (status: TabStatus) => void;
  onReconnect: () => void;
  /** Opened in the external browser instead. */
  /** Missing: the page must stay in this program. */
  onExternal?: (program: string) => void;
  /** Tree after the chosen user was saved for the host. */
  onTree?: (tree: Tree) => void;
}

/**
 * Embedded web tab: a native child webview positioned over this element.
 * Credentials and auto-login stay in Rust; this component only syncs geometry.
 */
export default function WebTab({ target, visible, menuOpen, onStatus, onReconnect, onExternal, onTree }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const labelRef = useRef<string | null>(null);
  const visibleRef = useRef(visible);
  const [error, setError] = useState<string | null>(null);
  /** The device list has several logins for this page. */
  const [askLogin, setAskLogin] = useState<MissingLogin | null>(null);
  const login = useRef<TypedLogin | null>(null);
  const [attempt, setAttempt] = useState(0);
  /** What happened to the login of the page. */
  const [pageLogin, setPageLogin] = useState<WebTabOpened["login"] | null>(null);
  const agree = useRef(false);

  const bounds = () => {
    const r = hostRef.current?.getBoundingClientRect();
    return r ? { x: r.left, y: r.top, width: r.width, height: r.height } : { x: 0, y: 0, width: 1, height: 1 };
  };

  useEffect(() => {
    let disposed = false;
    let frame = 0;
    const sync = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const label = labelRef.current;
        if (label) void api.webEmbedBounds(label, bounds()).catch(() => undefined);
      });
    };
    onStatus("connecting");
    api
      .webEmbedOpen(target, bounds(), login.current, agree.current)
      .then(async ({ label, login: done }) => {
        if (disposed) {
          await api.webEmbedClose(label);
          return;
        }
        labelRef.current = label;
        setPageLogin(done);
        if (!visibleRef.current) await api.webEmbedVisible(label, false);
        sync();
        onStatus("connected");
      })
      .catch((err) => {
        if (disposed) return;
        const missing = missingLogin(err);
        if (missing) setAskLogin(missing);
        else setError(errorText(err));
        onStatus("error");
      });

    const observer = new ResizeObserver(sync);
    if (hostRef.current) observer.observe(hostRef.current);
    window.addEventListener("resize", sync);
    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
      observer.disconnect();
      window.removeEventListener("resize", sync);
      const label = labelRef.current;
      labelRef.current = null;
      if (label) void api.webEmbedClose(label).catch(() => undefined);
    };
    // The webview lives as long as the tab; target never changes for a tab.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt]);

  useEffect(() => {
    visibleRef.current = visible;
    const label = labelRef.current;
    if (!label) return;
    void api
      .webEmbedVisible(label, visible)
      .then(() => (visible ? api.webEmbedBounds(label, bounds()) : undefined))
      .catch(() => undefined);
  }, [visible]);

  // Follow the open menus frame by frame, as the RDP tab does: they move after they open, submenus come and go.
  useEffect(() => {
    if (!visible || !menuOpen) return;
    let frame = 0;
    let sent = "";
    const send = (holes: ReturnType<typeof menuAreas>) => {
      const label = labelRef.current;
      if (label) void api.webEmbedHoles(label, bounds(), holes, window.devicePixelRatio).catch(() => undefined);
    };
    const follow = () => {
      const holes = menuAreas(document.querySelectorAll("[data-over-native]"));
      const key = JSON.stringify([labelRef.current, bounds(), holes]);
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
    };
  }, [visible, menuOpen]);

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-slate-800 px-2 py-1 text-xs text-slate-400">
        <button
          className="rounded px-1.5 hover:bg-slate-800 hover:text-slate-200"
          title={t("web.reload")}
          onClick={() => labelRef.current && void api.webEmbedReload(labelRef.current).catch(() => undefined)}
        >
          ⟳ {t("web.reload")}
        </button>
      </div>
      {pageLogin && pageLogin.kind !== "byHand" && pageLogin.exposed && (
        <div
          role="alert"
          className={`flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-amber-700 bg-amber-900 px-3 text-amber-200 ${
            pageLogin.kind === "ask" ? "py-2.5 text-sm" : "py-1.5 text-xs"
          }`}
          data-login-exposed={pageLogin.kind}
        >
          <span aria-hidden className="text-base leading-none">⚠</span>
          <span className="min-w-0 flex-1">
            <b className="font-semibold">{t(`web.exposed_${pageLogin.exposed}`)}.</b> {t(`web.exposed_${pageLogin.exposed}_hint`)}
            {pageLogin.kind === "ask" && ` ${t("web.exposed_waiting")}`}
          </span>
          {pageLogin.kind === "ask" && (
            <button
              type="button"
              className="shrink-0 rounded-md bg-amber-700 px-3 py-1.5 font-medium text-white hover:bg-amber-600"
              title={t("web.exposed_login_hint")}
              onClick={() => {
                agree.current = true;
                setPageLogin(null);
                setAttempt((a) => a + 1);
              }}
            >
              {t("web.exposed_login")}
            </button>
          )}
        </div>
      )}
      <div ref={hostRef} className="flex min-h-0 flex-1 items-center justify-center">
        {askLogin && (
          <PasswordPrompt
            target={target}
            missing={askLogin}
            onTree={onTree}
            onDone={(chosen) => {
              login.current = chosen;
              setAskLogin(null);
              setAttempt((a) => a + 1);
            }}
          />
        )}
        {error && (
          <div className="m-4 max-w-lg space-y-3 rounded-xl border border-red-800 bg-red-950 p-5 text-sm text-red-200">
            <p className="font-semibold">{t("web.failed")}</p>
            <div className="flex items-start gap-2">
              <p className="max-h-40 flex-1 select-text overflow-auto whitespace-pre-wrap break-words text-xs">{error}</p>
              <CopyButton text={error} />
            </div>
            <div className="flex flex-wrap justify-end gap-2">
              <button type="button" className="rounded-md px-3 py-1.5 hover:bg-red-900" onClick={onReconnect}>
                {t("web.retry")}
              </button>
              {onExternal && (
                <button
                  type="button"
                  className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500"
                  onClick={() => void api.webOpenExternal(target).then(onExternal).catch((err) => setError(errorText(err)))}
                >
                  {t("web.open_external")}
                </button>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
