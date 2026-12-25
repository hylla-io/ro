import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { bareName, deviceName, deviceTitle, setName } from "../shown-name";
import { claims, gave } from "./names";

test("a name this computer gave is said plainly, and any other as a claim", () => {
  expect(deviceName(gave("my-air"), "a device")).toBe("my-air");
  expect(deviceTitle(gave("my-air"), "a device")).toBe("my-air");
  expect(setName(gave("Work"))).toBe("Work");
  expect(deviceName(claims("my-air"), "a device")).toBe("“my-air” (calls itself so)");
  expect(deviceTitle(claims("my-air"), "a device")).toBe("calls itself “my-air”");
  expect(setName(claims("Work"))).toBe("“Work” (named on another computer)");
  for (const none of [null, undefined, claims(""), gave("")]) {
    expect(deviceName(none, "a device")).toBe("a device");
    expect(deviceTitle(none, "a device")).toBe("a device");
    expect(setName(none)).toBe("A key set");
    expect(bareName(none)).toBe("");
  }
});

/** Every source file of the frame, tests and generated files apart. */
const root = new URL("../../../", import.meta.url);
const sources = readdirSync(root, { recursive: true, encoding: "utf8" })
  .filter((path) => /\.(?:ts|svelte)$/u.test(path))
  .filter((path) => !/(?:^|\/)tests\/|^shared\/i18n\/|^shared\/ipc\/bindings\.ts$/u.test(path))
  .map((path): [string, string] => [path, readFileSync(new URL(path, root), "utf8")]);

const HELPER = "shared/lib/shown-name.ts";

/** A Markdown token's source is called `raw` too; it is no name. */
const MARKDOWN = ["features/assist/lib/markdown.ts", "features/notes/lib/markdown/parse.ts"];

/** Where a bare name is taken: only to compare it, or to put it in a field. */
const BARE: Record<string, RegExp[]> = {
  "features/settings/components/sections/SyncPage.svelte": [
    /taken=\{status\.devices\.map\(\(device\) => bareName\(device\.name\)\)\}/gu,
  ],
  "features/settings/components/KeySetsGroup.svelte": [
    /draft = bareName\(set\.name\);/gu,
    /name === bareName\(set\.name\)/gu,
  ],
};

test("the helper is the only way from a device's or a set's name to words", () => {
  expect(sources.length).toBeGreaterThan(200);
  expect(sources.some(([path]) => path === HELPER)).toBe(true);
  // Types hold the rest: a `ShownName` is no string, so no sentence takes it.
  const readers = sources.filter(
    ([path, text]) =>
      path !== HELPER &&
      !MARKDOWN.includes(path) &&
      /(?<!\$state|String)\.raw\b|\.vouched\b|agent_work_claimed_name|sync_calls_itself|key_sets_claimed_name/u.test(
        text,
      ),
  );
  expect(readers.map(([path]) => path)).toEqual([]);
  for (const [path, text] of sources) {
    if (path === HELPER) continue;
    const allowed = (BARE[path] ?? []).reduce((left, use) => left.replace(use, ""), text);
    expect(allowed.match(/bareName\(/gu), path).toBeNull();
  }
});
