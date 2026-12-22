/**
 * The few matchers the kit's tests use, on node:assert, so the tests run under node --test with no test library.
 * Written for ro; the tests themselves came from Lära with bun:test's expect.
 */
import assert from "node:assert/strict";

export function expect(actual: unknown) {
  return {
    toBe: (want: unknown) => assert.ok(Object.is(actual, want), "expected " + String(want) + ", got " + String(actual)),
    toEqual: (want: unknown) => assert.deepStrictEqual(actual, want),
    toThrow: () => assert.throws(actual as () => unknown),
    toMatch: (re: RegExp) => assert.match(String(actual), re),
    toBeNull: () => assert.equal(actual, null),
    toBeLessThanOrEqual: (n: number) => assert.ok((actual as number) <= n, String(actual) + " is above " + String(n)),
    toContain: (part: unknown) => assert.ok((actual as string | unknown[]).includes(part as never), "missing " + String(part)),
    not: {
      toBe: (want: unknown) => assert.ok(!Object.is(actual, want), "expected anything but " + String(want)),
    },
  };
}
