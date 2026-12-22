import { t } from "../i18n";
import CopyButton from "./CopyButton";
import { useEffect, useRef, useState } from "react";
import { api, errorText, type Target } from "../api";
import type { TabStatus } from "./TerminalView";

interface Props {
  target: Target;
  /** Tab is active and nothing (dialog, menu) covers the content area. */
  visible: boolean;
  onStatus: (status: TabStatus) => void;
  onReconnect: () => void;
  /** Opened in the external browser instead. */
  onExternal: (program: string) => void;
}

/**
 * Embedded web tab: a native child webview positioned over this element.
 * Credentials and auto-login stay in Rust; this component only syncs geometry.
 */
export default function WebTab({ target, visible, onStatus, onReconnect, onExternal }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const labelRef = useRef<string | null>(null);
  const visibleRef = useRef(visible);
  const [error, setError] = useState<string | null>(null);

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
      .webEmbedOpen(target, bounds())
      .then(async (label) => {
        if (disposed) {
          await api.webEmbedClose(label);
          return;
        }
        labelRef.current = label;
        if (!visibleRef.current) await api.webEmbedVisible(label, false);
        sync();
        onStatus("connected");
      })
      .catch((err) => {
        if (disposed) return;
        setError(errorText(err));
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
  }, []);

  useEffect(() => {
    visibleRef.current = visible;
    const label = labelRef.current;
    if (!label) return;
    void api
      .webEmbedVisible(label, visible)
      .then(() => (visible ? api.webEmbedBounds(label, bounds()) : undefined))
      .catch(() => undefined);
  }, [visible]);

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
      <div ref={hostRef} className="flex min-h-0 flex-1 items-center justify-center">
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
              <button
                type="button"
                className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500"
                onClick={() => void api.webOpenExternal(target).then(onExternal).catch((err) => setError(errorText(err)))}
              >
                {t("web.open_external")}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
