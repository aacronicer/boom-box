// SPDX-License-Identifier: Apache-2.0
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

// Bundled fonts (OFL / Apache 2.0): served by the core, so phones need no internet.
import "@fontsource/barlow-condensed/latin-600.css";
import "@fontsource/barlow-condensed/latin-700.css";
import "@fontsource/barlow-condensed/latin-700-italic.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@fontsource/permanent-marker/latin-400.css";

import { App } from "./App";
import "./index.css";
import { boot } from "./lib/client";
import { installDecorPause } from "./lib/decor";
import { captureInstallPrompt } from "./lib/install";
import { registerServiceWorker } from "./lib/sw";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

captureInstallPrompt();
installDecorPause();
registerServiceWorker();
void boot();
