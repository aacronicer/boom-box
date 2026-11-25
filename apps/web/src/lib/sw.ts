// SPDX-License-Identifier: Apache-2.0
// The service worker (public/sw.js) makes Boom Box a full PWA where browsers
// allow one: https addresses (e.g. Tailscale Serve, or a future relay). The
// LAN's plain http can't have one, and the desktop window (loopback) must not
// — it would serve a stale UI after an update.

const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]", "::1"]);

export function wantsServiceWorker(loc: { protocol: string; hostname: string }, secure: boolean): boolean {
  return secure && loc.protocol === "https:" && !LOOPBACK.has(loc.hostname);
}

export function registerServiceWorker(): void {
  if (!("serviceWorker" in navigator) || !wantsServiceWorker(location, window.isSecureContext)) return;
  window.addEventListener("load", () => {
    navigator.serviceWorker.register("/sw.js").catch(() => {
      // Installability is a bonus; the app works the same without it.
    });
  });
}
