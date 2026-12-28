import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, type TreeNode } from "../api";
import { ChromeIcon, IconButton } from "../chromeIcons";
import { lineTone, markText, markTint, STATUS_DOT } from "../colors";
import { logError } from "../errorLog";
import { macForms, type Address } from "../address";
import type { WatchState } from "../deviceWatch";
import { bareHandover, type Handover } from "../handover";
import { setLang, t, useLang } from "../i18n";
import { listenHere, onOrder, PROPS_EVENT, report, type TerminalReports, type WindowTab } from "../tabWindows";
import type { PasteState } from "../safePaste";
import { setLocked } from "../lockState";
import { applyTheme } from "../themes";
import { applyAdvanced } from "../useAdvanced";
import { applyLook } from "../useLook";
import type { MenuItem } from "./ContextMenu";
import IpCalcDialog from "./IpCalc";
import TerminalStatus, { maySend, RollbackDialog } from "./TerminalStatus";
import TerminalView, { type TerminalHandle } from "./TerminalView";

/** How often work in this window is reported, for the automatic lock. */
const ACTIVE_EVERY_MS = 5000;
/** The last screen is given up when the session does not answer for this long. */
const RELEASE_LIMIT_MS = 4000;

const NO_HOSTS: TreeNode[] = [];

const focusTerminal = () => document.querySelector<HTMLElement>("[data-ask] input, [data-ask] button, .xterm-helper-textarea")?.focus();

/** The same object as long as its content is the same: a new one would connect again. */
function useSame<T>(value: T): T {
  const text = JSON.stringify(value) ?? "";
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => value, [text]);
}

/** Window with the terminal of one tab. Closing it gives the terminal back to the main window. */
export default function TabWindow() {
  useLang();
  const [start, setStart] = useState<{ key: string; handover: Handover | null } | null>(null);
  const [tab, setTab] = useState<WindowTab | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const terminal = useRef<TerminalHandle | null>(null);
  const [paste, setPaste] = useState<PasteState | null>(null);
  const [watch, setWatch] = useState<WatchState | null>(null);
  const [selected, setSelected] = useState<Address | null>(null);
  /** The countdown is being looked at. */
  const [rollbackOpen, setRollbackOpen] = useState(false);
  const [calc, setCalc] = useState<string | null>(null);

  const leaving = useRef(false);
  const goBack = useCallback(async () => {
    if (leaving.current) return;
    if (terminal.current?.busy()) return setNotice(t("paste.no_move"));
    leaving.current = true;
    let handover: Handover | null = null;
    try {
      const limit = new Promise<never>((_, reject) => window.setTimeout(() => reject(new Error("no answer from the session")), RELEASE_LIMIT_MS));
      if (terminal.current) handover = await Promise.race([terminal.current.release(), limit]);
    } catch (err) {
      // The session itself still goes back.
      logError("tab window", err);
    }
    try {
      await api.tabWindowReturn(handover);
    } catch (err) {
      leaving.current = false;
      setNotice(errorText(err));
    }
  }, []);

  useEffect(() => {
    const props = listenHere<WindowTab>(PROPS_EVENT, setTab);
    let key = "";
    const orders = onOrder((message) => {
      if (message.type === "back") void goBack();
      else report({ key, type: "sent", id: message.id, result: terminal.current?.send(message.text, message.run) ?? "closed" });
    });
    // The window closes when the main window has the terminal.
    const closing = getCurrentWindow().onCloseRequested((event) => {
      event.preventDefault();
      void goBack();
    });
    Promise.all([props.ready, orders.ready, closing])
      .then(() => api.tabWindowStart())
      .then((first) => {
        key = first.key;
        const { sessionId, status } = first.props;
        // Without a handover the page was loaded again; the session goes on.
        const again = sessionId && (status === "connected" || status === "closed") ? bareHandover(sessionId, status === "closed", first.props.watch) : null;
        setTab((now) => now ?? first.props);
        setStart({ key, handover: first.handover ?? again });
      })
      .catch((err) => setNotice(errorText(err)));
    return () => {
      props.stop();
      orders.stop();
      void closing.then((unlisten) => unlisten());
    };
  }, [goBack]);

  const key = start?.key ?? null;
  useEffect(() => {
    if (!key) return;
    let last = 0;
    const mark = () => {
      if (Date.now() - last < ACTIVE_EVERY_MS) return;
      last = Date.now();
      report({ key, type: "active" });
    };
    const events = ["keydown", "mousedown", "mousemove", "wheel"] as const;
    for (const ev of events) window.addEventListener(ev, mark, { capture: true, passive: true });
    window.addEventListener("focus", focusTerminal);
    return () => {
      for (const ev of events) window.removeEventListener(ev, mark, { capture: true });
      window.removeEventListener("focus", focusTerminal);
    };
  }, [key]);

  // As in the main window: the WebView's own menu only where text can be edited.
  useEffect(() => {
    const onMenu = (e: MouseEvent) => {
      if (!(e.target as HTMLElement | null)?.closest("input, textarea, .xterm")) e.preventDefault();
    };
    window.addEventListener("contextmenu", onMenu);
    return () => window.removeEventListener("contextmenu", onMenu);
  }, []);

  const theme = useSame(tab?.theme);
  useEffect(() => {
    if (theme) applyTheme(theme);
  }, [theme]);
  const look = useSame(tab?.look);
  useLayoutEffect(() => {
    if (look) applyLook(look);
  }, [look]);
  const advanced = tab?.advanced;
  useLayoutEffect(() => {
    if (advanced !== undefined) applyAdvanced(advanced);
  }, [advanced]);
  const windowTheme = tab?.windowTheme ?? null;
  useEffect(() => {
    if (key) getCurrentWindow().setTheme(windowTheme).catch(() => undefined);
  }, [key, windowTheme]);
  const lang = tab?.lang;
  useEffect(() => {
    if (lang) void setLang(lang);
  }, [lang]);
  const locked = !!tab?.locked;
  useLayoutEffect(() => {
    setLocked(locked);
    if (locked) (document.activeElement as HTMLElement | null)?.blur();
    else focusTerminal();
  }, [locked]);
  const target = useSame(tab?.target);
  const prefs = useSame(tab?.prefs);

  if (!tab || !key || !target || !prefs) return notice ? <p className="p-4 text-sm text-red-300">{notice}</p> : null;

  const tell =
    <K extends keyof TerminalReports>(type: K) =>
    (value: TerminalReports[K]) =>
      report({ key, type, value } as Parameters<typeof report>[0]);
  const { title, address, color } = tab;
  const { fresh } = tab.look;
  const { rollback, unsaved } = watch ?? tab.watch;
  const copyText = (text: string) =>
    navigator.clipboard
      .writeText(text)
      .then(() => setNotice(t("app.copied", { text })))
      .catch((err) => setNotice(errorText(err)));
  /** Hosts and the port test belong to the main window. */
  function addressItems(at: Address): (MenuItem | "separator")[] {
    const copy = (text: string): MenuItem => ({ label: text, hint: t("common.copy"), run: () => void copyText(text) });
    if (at.kind === "mac") return macForms(at.mac).map(copy);
    return [copy(at.ip), { label: t("calc.title"), advanced: true, run: () => setCalc(at.network ?? `${at.ip}${at.ip.includes(":") ? "/64" : "/24"}`) }];
  }
  /** Only what the dialog has shown, and only at a prompt of the device it is for. */
  function sendForRollback(command: string) {
    const handle = terminal.current;
    if (!handle || !rollback) return setNotice(t("rollback.no_session"));
    if (!maySend(rollback, handle, command)) return;
    const result = handle.send(command, true);
    if (result === "sent") setRollbackOpen(false);
    else setNotice(t(result === "busy" ? "paste.busy" : result === "pager" ? "command.pager" : "rollback.no_session"));
  }
  return (
    <>
    <div className="flex h-full flex-col" inert={locked} style={locked ? { visibility: "hidden" } : undefined}>
      <header className="relative flex h-9 shrink-0 items-center gap-2 border-b border-slate-800 bg-slate-900 pr-1.5 text-[13px]" style={fresh ? undefined : markTint(color)}>
        {/* In the new looks the title is the tab in front, as in the main window. */}
        <span data-on data-status={tab.status} className={`relative flex h-full min-w-0 items-center gap-2 pl-3 ${fresh ? "look-tab bg-slate-950 pr-3" : ""}`} style={fresh ? lineTone(color) : undefined}>
          {fresh && <span className="tab-line pointer-events-none" />}
          {(!fresh || tab.status === "error") && <span className={`h-2 w-2 shrink-0 rounded-full ${STATUS_DOT[tab.status]}`} />}
          <span className="truncate font-semibold text-slate-100" style={fresh ? undefined : markText(color)}>
            {title}
          </span>
        </span>
        {address && address !== title && <span className="min-w-0 truncate text-slate-500">{address}</span>}
        {tab.logPath && (
          <span className="shrink-0 rounded bg-red-600/20 px-1.5 text-[11px] font-semibold text-red-400" title={t("tabs.log_on", { path: tab.logPath })}>
            LOG
          </span>
        )}
        <span className="ml-auto flex shrink-0 items-center gap-1 text-xs">
          <TerminalStatus
            paste={paste && paste.phase !== "done" ? { title, state: paste, onOpen: focusTerminal } : null}
            rollback={rollback && { rollback, onOpen: () => setRollbackOpen(true) }}
            unsaved={tab.unsavedWarning ? unsaved : null}
            address={selected}
            addressItems={addressItems}
            nodes={NO_HOSTS}
          />
          {tab.broadcast !== "off" && (
            <span className="flex h-6 items-center gap-1 rounded-md bg-red-600 px-1.5 text-xs font-semibold text-white">
              <ChromeIcon name="broadcast" size={14} />
              {t("window.broadcast")}
            </span>
          )}
          <IconButton icon="refresh" label={t("tabmenu.reconnect")} onClick={() => report({ key, type: "reconnect" })} />
          <button type="button" className="flex h-7 items-center gap-1.5 rounded-md px-2 text-xs text-slate-300 hover:bg-slate-800" onClick={() => void goBack()}>
            <ChromeIcon name="windowBack" size={15} />
            {t("window.back")}
          </button>
        </span>
      </header>
      {tab.broadcast !== "off" && <div className="h-0.5 shrink-0 bg-red-600" />}
      {notice && (
        <div className="flex items-center bg-sky-950 px-3 py-1.5 text-sm text-sky-200">
          <span className="mr-auto select-text">{notice}</span>
          <button title={t("common.close")} aria-label={t("common.close")} onClick={() => setNotice(null)}>
            ×
          </button>
        </div>
      )}
      <div className="min-h-0 flex-1 bg-slate-950">
        <TerminalView
          target={target}
          name={address && address !== title ? `${title} \u00b7 ${address}` : title}
          mirrored={tab.mirrored}
          serial={null}
          attempt={tab.attempt}
          handover={start?.handover ?? undefined}
          visible
          active
          exposed
          prefs={prefs}
          log={tab.log}
          onStatus={(status) => {
            tell("onStatus")(status);
            // The first one comes when the terminal is drawn, or cannot be.
            focusTerminal();
            void api.tabWindowReady().then(focusTerminal, () => undefined);
          }}
          onSession={tell("onSession")}
          onInput={(data) => tab.broadcast === "mirror" && tell("onInput")(data)}
          onSftpSupport={tell("onSftpSupport")}
          onServerId={tell("onServerId")}
          onHandle={(handle) => {
            terminal.current = handle;
          }}
          onWeakCrypto={tell("onWeakCrypto")}
          onKeyExchange={tell("onKeyExchange")}
          onLog={tell("onLog")}
          onPaste={(state) => {
            setPaste(state);
            tell("onPaste")(state);
          }}
          onWatch={(state) => {
            setWatch(state);
            tell("onWatch")(state);
          }}
          onAddress={(at) => {
            setSelected(at);
            tell("onAddress")(at);
          }}
          onWarning={setNotice}
          onTree={() => report({ key, type: "tree" })}
        />
      </div>
      {calc !== null && <IpCalcDialog start={calc} onClose={() => setCalc(null)} />}
      {rollbackOpen && rollback && (
        <RollbackDialog
          rollback={rollback}
          step={() => terminal.current?.confirmStep(rollback) ?? { need: "prompt" }}
          onSend={sendForRollback}
          onDismiss={() => {
            setRollbackOpen(false);
            terminal.current?.dismissRollback(rollback.device);
          }}
          onClose={() => setRollbackOpen(false)}
        />
      )}
    </div>
    {locked && (
      <div className="fixed inset-0 z-[1000] flex flex-col items-center justify-center gap-4 p-6 text-center text-sm text-slate-400" data-lock-screen>
        <ChromeIcon name="lock" size={36} />
        <p>{t("window.locked")}</p>
        <button type="button" className="rounded-md border border-slate-700 px-3 py-1.5 text-slate-300 hover:border-sky-600 hover:bg-slate-900" onClick={() => void api.mainWindowFocus().catch(() => undefined)}>
          {t("window.locked_open")}
        </button>
      </div>
    )}
    </>
  );
}
