import { describe, expect, it } from "vitest";
import type { RetouchOperation } from "../types/domain";
import { hitTestRetouchOperation, removeOperation, replaceOperation } from "./retouch";

const baseOperation: RetouchOperation = {
  id: 1,
  imageId: 3,
  kind: "clone",
  source: { x: 0.1, y: 0.1 },
  target: { x: 0.5, y: 0.5 },
  radius: 0.08,
  feather: 0.35,
  opacity: 1,
  enabled: true,
};

describe("retouch helpers", () => {
  it("selects an operation when the point hits its target ring", () => {
    expect(hitTestRetouchOperation([baseOperation], { x: 0.54, y: 0.5 })?.id).toBe(1);
  });

  it("ignores disabled operations", () => {
    expect(
      hitTestRetouchOperation([{ ...baseOperation, enabled: false }], { x: 0.5, y: 0.5 }),
    ).toBeNull();
  });

  it("prefers the most recently drawn operation on overlap", () => {
    const later = { ...baseOperation, id: 2, target: { x: 0.52, y: 0.5 } };

    expect(hitTestRetouchOperation([baseOperation, later], { x: 0.51, y: 0.5 })?.id).toBe(2);
  });

  it("replaces and removes operations by id", () => {
    const replaced = replaceOperation([baseOperation], { ...baseOperation, opacity: 0.5 });

    expect(replaced).toHaveLength(1);
    expect(replaced[0].opacity).toBe(0.5);
    expect(removeOperation(replaced, 1)).toEqual([]);
  });
});
