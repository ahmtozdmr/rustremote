import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import ErrorBoundary from "./components/ErrorBoundary";
import { installErrorLog } from "./errorLog";
import "./index.css";
import { installLockGuard } from "./lockState";
import { startSplash } from "./splash";

installErrorLog();
installLockGuard();
startSplash();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <ErrorBoundary>
        <App />
      </ErrorBoundary>
    </StrictMode>,
  );
}
