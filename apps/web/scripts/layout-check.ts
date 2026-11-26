// SPDX-License-Identifier: Apache-2.0
// Layout check against a running core, in headless Chrome: at widths from
// 360 to 1920 px, no sideways scroll, no control overlapping another, nothing
// poking out of its panel, and every control at least 44 × 44 px
// (docs/DESIGN.md). Exits 1 on any problem.
//
//   cargo run -p boomboxd -- --backend mock --bind 127.0.0.1:47999 --data-dir /tmp/bb-check
//   bun scripts/layout-check.ts http://127.0.0.1:47999 "$(cat /tmp/bb-check/local-token)"

const [, , core, token] = process.argv;
if (!core || !token) {
  console.error("usage: bun scripts/layout-check.ts <core url> <local token>");
  process.exit(2);
}

const WIDTHS: Array<[number, number]> = [
  [1920, 1000], [1760, 950], [1600, 900], [1536, 864], [1440, 900],
  [1280, 800], [1024, 768], [768, 1024], [390, 844], [360, 780],
];

const port = 9300 + Math.floor(Math.random() * 600);
const profile = `${process.env.TMPDIR ?? "/tmp"}/bb-layout-${port}`;
const chrome = Bun.spawn(
  ["google-chrome", "--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--no-first-run", "--disable-gpu", "about:blank"],
  { stdout: "ignore", stderr: "ignore" },
);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

let targets: Array<{ type: string; webSocketDebuggerUrl: string }> = [];
for (let i = 0; i < 50 && targets.length === 0; i++) {
  try {
    targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  } catch {
    await sleep(200);
  }
}
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("Chrome did not start");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const pending = new Map<number, (v: { result?: { result?: { value?: unknown } } }) => void>();
ws.onmessage = (e) => {
  const m = JSON.parse(String(e.data));
  if (m.id && pending.has(m.id)) {
    pending.get(m.id)!(m);
    pending.delete(m.id);
  }
};
const send = (method: string, params: object = {}) =>
  new Promise<{ result?: { result?: { value?: unknown } } }>((r) => {
    const i = ++id;
    pending.set(i, r);
    ws.send(JSON.stringify({ id: i, method, params }));
  });
const evaluate = async (expression: string) =>
  (await send("Runtime.evaluate", { expression, returnByValue: true })).result?.result?.value;

// Runs in the page: the problems at the current width.
const CHECK = `(() => {
  const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const label = (e) => (e.getAttribute("aria-label") || e.textContent || e.type || "").trim().slice(0, 30);
  const out = [];
  if (document.documentElement.scrollWidth > document.documentElement.clientWidth) out.push("sideways scroll");
  for (const w of document.querySelectorAll("section .well")) {
    const R = w.getBoundingClientRect();
    for (const e of w.querySelectorAll("button, input, li, h3, p, .keybank, .fader-plate")) {
      if (!vis(e)) continue;
      const r = e.getBoundingClientRect();
      if (r.left < R.left - 1 || r.right > R.right + 1 || r.top < R.top - 1 || r.bottom > R.bottom + 1)
        out.push("outside its panel: " + label(e));
    }
  }
  const controls = [...document.querySelectorAll("button, input")].filter(vis);
  for (let i = 0; i < controls.length; i++) for (let j = i + 1; j < controls.length; j++) {
    const [a, b] = [controls[i], controls[j]];
    if (a.contains(b) || b.contains(a)) continue;
    const A = a.getBoundingClientRect(), B = b.getBoundingClientRect();
    const x = Math.min(A.right, B.right) - Math.max(A.left, B.left), y = Math.min(A.bottom, B.bottom) - Math.max(A.top, B.top);
    if (x > 1 && y > 1) out.push("overlap: " + label(a) + " × " + label(b));
  }
  for (const e of controls) {
    const r = (e.type === "checkbox" ? e.closest("label") : e).getBoundingClientRect();
    if (r.width < 44 || r.height < 44) out.push("under 44 px: " + label(e) + " " + Math.round(r.width) + "×" + Math.round(r.height));
  }
  return out;
})()`;

await send("Page.enable");
await send("Page.navigate", { url: `${core}/#token=${token}` });
await sleep(2500);
let failures = 0;
for (const [w, h] of WIDTHS) {
  await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: w < 800 });
  await sleep(400);
  const problems = ((await evaluate(CHECK)) as string[] | undefined) ?? ["the check did not run"];
  failures += problems.length;
  console.log(`${String(w).padStart(4)} px: ${problems.length === 0 ? "ok" : problems.slice(0, 8).join(" | ")}`);
}
ws.close();
chrome.kill();
process.exit(failures === 0 ? 0 : 1);
