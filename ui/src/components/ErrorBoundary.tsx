import { Component, type ErrorInfo, type ReactNode } from "react";
import { api, errorText } from "../api";
import { logError } from "../errorLog";
import { t } from "../i18n";
import { endSplash } from "../splash";

interface State {
  error: unknown;
  failed: boolean;
  note: string | null;
}

/** Recovery screen instead of an empty window when rendering fails. */
export default class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null, failed: false, note: null };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    return { error, failed: true };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    logError("render", error, info.componentStack ?? undefined);
    endSplash();
  }

  copyLog = async () => {
    try {
      await navigator.clipboard.writeText(await api.logTail());
      this.setState({ note: t("common.copied") });
    } catch (err) {
      this.setState({ note: errorText(err) });
    }
  };

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="flex h-full items-center justify-center bg-slate-950 p-6 text-slate-200">
        <div className="max-w-lg space-y-4 rounded-xl border border-slate-700 bg-slate-900 p-6">
          <h1 className="text-lg font-semibold">{t("crash.title")}</h1>
          <p className="text-sm text-slate-400">{t("crash.text")}</p>
          <p className="max-h-32 select-text overflow-auto rounded bg-slate-950 p-2 font-mono text-xs text-red-400">{errorText(this.state.error)}</p>
          <div className="flex items-center justify-end gap-2">
            {this.state.note && (
              <span role="status" className="mr-auto text-xs text-slate-400">
                {this.state.note}
              </span>
            )}
            <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={() => void this.copyLog()}>
              {t("crash.copy_log")}
            </button>
            <button type="button" className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500" onClick={() => window.location.reload()}>
              {t("crash.reload")}
            </button>
          </div>
        </div>
      </div>
    );
  }
}
