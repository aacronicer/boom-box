// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { shouldPause } from "./decor";

test("decoration pauses while adjusting or hidden", () => {
  expect(shouldPause({ adjusting: false, hidden: false })).toBe(false);
  expect(shouldPause({ adjusting: true, hidden: false })).toBe(true);
  expect(shouldPause({ adjusting: false, hidden: true })).toBe(true);
});
