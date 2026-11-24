// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { parseFx, shouldPause } from "./decor";

test("decoration pauses while adjusting or hidden", () => {
  expect(shouldPause({ adjusting: false, hidden: false })).toBe(false);
  expect(shouldPause({ adjusting: true, hidden: false })).toBe(true);
  expect(shouldPause({ adjusting: false, hidden: true })).toBe(true);
});

test("continuous animation is off unless turned on", () => {
  expect(parseFx(null)).toBe(false);
  expect(parseFx("off")).toBe(false);
  expect(parseFx("garbage")).toBe(false);
  expect(parseFx("on")).toBe(true);
});
