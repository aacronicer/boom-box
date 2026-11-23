// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { throttle } from "./throttle";

test("throttle runs the first call at once and delivers the last value", async () => {
  const calls: number[] = [];
  const t = throttle((v: number) => calls.push(v), 30);
  t(1);
  t(2);
  t(3);
  expect(calls).toEqual([1]);
  await Bun.sleep(45);
  expect(calls).toEqual([1, 3]);
  t(4);
  t.flush();
  expect(calls).toEqual([1, 3, 4]);
  // Still inside the window after the flush: both wait, then cancel drops them.
  t(5);
  t(6);
  t.cancel();
  await Bun.sleep(45);
  expect(calls).toEqual([1, 3, 4]);
});
