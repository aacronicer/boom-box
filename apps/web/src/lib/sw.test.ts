// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { wantsServiceWorker } from "./sw";

test("only on real https addresses, never the desktop window or the LAN's http", () => {
  expect(wantsServiceWorker({ protocol: "https:", hostname: "pc.tailnet.ts.net" }, true)).toBe(true);
  expect(wantsServiceWorker({ protocol: "http:", hostname: "192.168.1.40" }, false)).toBe(false);
  expect(wantsServiceWorker({ protocol: "http:", hostname: "127.0.0.1" }, true)).toBe(false);
  expect(wantsServiceWorker({ protocol: "https:", hostname: "localhost" }, true)).toBe(false);
});
