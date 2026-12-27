import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { showWindow } from "./ipc";
import { setLanguage, t } from "./lib/text";
import { connect } from "./state/app";
import { errorText, showNotice } from "./state/notices";
import { startPolling } from "./state/status";
import { openDialog, useView } from "./state/view";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/controls.css";
import "./styles/layout.css";
import "./styles/dialogs.css";

// Until the settings are known.
setLanguage(navigator.language.startsWith("ru") ? "ru" : "en");

const root = createRoot(document.getElementById("root") ?? document.body);

// The menu of the browser would offer things that make no sense here.
document.addEventListener("contextmenu", (event) => {
  const field = event.target instanceof HTMLElement && event.target.closest("input, textarea");
  if (!field) event.preventDefault();
});

try {
  await connect({
    notice: showNotice,
    closeRequested: () => {
      if (!useView.getState().dialogs.some((d) => d.type === "close")) openDialog({ type: "close" });
    },
  });
  startPolling();
  root.render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
} catch (error) {
  root.render(
    <main className="fatal" role="alert">
      <h1>{t("Recadra could not start its user interface.")}</h1>
      <p>{errorText(error)}</p>
    </main>,
  );
}
// Two frames later the first picture is on the screen.
requestAnimationFrame(() => requestAnimationFrame(() => void showWindow()));
// Hidden windows do not always get animation frames.
setTimeout(() => void showWindow(), 1000);
