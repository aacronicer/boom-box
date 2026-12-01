// SPDX-License-Identifier: Apache-2.0
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

import pkg from "./package.json" with { type: "json" };

/** The core daemon (`boomboxd`) in development. */
const CORE = process.env.BOOMBOX_CORE ?? "http://localhost:47800";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // The release version, shown on the case next to the BETA sticker.
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  server: {
    proxy: {
      "/ws": { target: CORE, ws: true, changeOrigin: true },
      "/api": { target: CORE, changeOrigin: true },
      // Only the POST goes to the core: `GET /pair?code=...` is the SPA's own page.
      "/pair": {
        target: CORE,
        changeOrigin: true,
        bypass: (req) => (req.method === "POST" ? undefined : "/index.html"),
      },
    },
  },
  build: {
    target: "es2022",
    sourcemap: true,
  },
});
