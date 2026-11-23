// SPDX-License-Identifier: Apache-2.0
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

/** The core daemon (`boomboxd`) in development. */
const CORE = process.env.BOOMBOX_CORE ?? "http://localhost:47800";

export default defineConfig({
  plugins: [react(), tailwindcss()],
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
