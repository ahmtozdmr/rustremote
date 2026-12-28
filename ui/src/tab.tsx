// Page of a window that shows a single tab, see `tab_window.rs`.
import { createRoot } from "react-dom/client";
import ErrorBoundary from "./components/ErrorBoundary";
import TabWindow from "./components/TabWindow";
import { installErrorLog } from "./errorLog";
import "./index.css";
import { installLockGuard } from "./lockState";

installErrorLog();
installLockGuard();

const root = document.getElementById("root");
// Without StrictMode: opening the view twice would take the running terminal over twice.
if (root) {
  createRoot(root).render(
    <ErrorBoundary>
      <TabWindow />
    </ErrorBoundary>,
  );
}
