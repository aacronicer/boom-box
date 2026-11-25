// SPDX-License-Identifier: Apache-2.0
// Boom Box service worker: network first, so the UI always comes from the
// computer when it is reachable; the last good copy of the app shell is kept
// so the app still opens (and says "Link lost") when it isn't.
// Registered only on https (see src/lib/sw.ts).

const CACHE = "boombox-shell-v1";
const LIVE = ["/ws", "/api/", "/pair"];

self.addEventListener("install", () => self.skipWaiting());

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (req.method !== "GET" || url.origin !== self.location.origin) return;
  if (LIVE.some((p) => url.pathname === p || url.pathname.startsWith(p))) return;

  event.respondWith(
    fetch(req)
      .then((res) => {
        if (res.ok && res.type === "basic") {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(req.mode === "navigate" ? "/" : req, copy));
        }
        return res;
      })
      .catch(async () => {
        const cached = await caches.match(req.mode === "navigate" ? "/" : req);
        return cached ?? Response.error();
      }),
  );
});
