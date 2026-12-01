// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { AUTHOR, versionLabel } from "./release";

test("version label", () => {
  expect(versionLabel("0.10.0")).toBe("v0.10.0");
  expect(versionLabel("dev")).toBe("dev");
});

test("the author link goes to GitHub over https", () => {
  expect(AUTHOR.url).toBe("https://github.com/aacronicer");
});
