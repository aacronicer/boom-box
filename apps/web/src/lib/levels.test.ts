// SPDX-License-Identifier: Apache-2.0
import { expect, test } from "bun:test";

import { NEEDLE_MAX, NEEDLE_REST, SILENT, currentLevels, needleAngle, setLevels, subscribeLevels, wantLevels } from "./levels";

test("needle follows the level in dB", () => {
  const level = (db: number) => ((db + 60) / 60) * 100;
  expect(needleAngle(0)).toBe(NEEDLE_REST);
  expect(needleAngle(level(-55))).toBe(NEEDLE_REST); // below the scale
  expect(needleAngle(level(-26.5))).toBeCloseTo(0); // upright
  expect(needleAngle(level(-14.75))).toBeCloseTo(24); // start of the red
  expect(needleAngle(level(-3))).toBeCloseTo(NEEDLE_MAX);
  expect(needleAngle(100)).toBe(NEEDLE_MAX);
  expect(needleAngle(250)).toBe(NEEDLE_MAX);
  expect(needleAngle(-5)).toBe(NEEDLE_REST);
});

test("subscribers get the current value, then only changes", () => {
  setLevels(SILENT);
  const seen: number[] = [];
  const stop = subscribeLevels((l) => seen.push(l.left));
  setLevels({ left: 70, right: 60 });
  setLevels({ left: 70, right: 60 });
  setLevels({ left: 72, right: 61 });
  stop();
  setLevels({ left: 10, right: 10 });
  expect(seen).toEqual([0, 70, 72]);
  expect(currentLevels()).toEqual({ left: 10, right: 10 });
  setLevels(SILENT);
});

test("levels are wanted only while the page is visible", () => {
  expect(wantLevels({ visibilityState: "visible" })).toBe(true);
  expect(wantLevels({ visibilityState: "hidden" })).toBe(false);
});
