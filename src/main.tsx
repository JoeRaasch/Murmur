import "@fontsource-variable/inter";
import "./styles/app.css";
import "./lib/report-errors";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { reportWindowKeys } from "./lib/windowKeys";

// The global shortcut can't see keys pressed in this window; report them.
reportWindowKeys();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
