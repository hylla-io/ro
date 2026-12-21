import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { i18nLocales } from "./i18n-locales.ts";

type KeyGenerator = (input: { id: string; sourceCode: string }) => string | false | undefined;

const MESSAGE = "/repo/frame/src/shared/i18n/messages/search_shortcut_url.js";
const SOURCE = [
  "export const search_shortcut_url = ((i, options = {}) => {",
  "\tgetLocale()",
  "\treturn `Search URL with ${i?.query}`",
  "});",
].join("\n");

let folder: string | undefined;

afterEach(() => {
  if (folder) rmSync(folder, { recursive: true, force: true });
  folder = undefined;
});

function messages(keys: string[]) {
  folder ??= mkdtempSync(join(tmpdir(), "i18n-locales-"));
  writeFileSync(
    join(folder, "en.json"),
    JSON.stringify(Object.fromEntries(keys.map((key) => [key, key]))),
  );
  return pathToFileURL(`${folder}/`);
}

function cacheKeys(plugin: ReturnType<typeof i18nLocales>) {
  const generators: KeyGenerator[] = [];
  const hook = plugin.configureVitest as (context: unknown) => void;
  hook({ defineCacheKeyGenerator: (generator: KeyGenerator) => generators.push(generator) });
  return (id: string) => generators.map((generator) => generator({ id, sourceCode: SOURCE }));
}

function rewrite(plugin: ReturnType<typeof i18nLocales>) {
  const transform = plugin.transform as (
    this: unknown,
    code: string,
    id: string,
  ) => { code: string } | null;
  const context = {
    addWatchFile() {},
    error(message: string) {
      throw new Error(message);
    },
  };
  return transform.call(context, SOURCE, MESSAGE)?.code;
}

describe("i18n-locales", () => {
  it("reads a message's translation by its index in en.json", () => {
    const plugin = i18nLocales(messages(["a", "search_shortcut_url"]));
    expect(rewrite(plugin)).toContain("return translated(1, i) ?? `Search URL with");
  });

  it("follows a key added before a message, though the message's own file is unchanged", () => {
    const url = messages(["a", "search_shortcut_url"]);
    const plugin = i18nLocales(url);
    const key = cacheKeys(plugin);
    const before = key(MESSAGE);
    expect(rewrite(plugin)).toContain("translated(1, i)");

    messages(["a", "b", "c", "search_shortcut_url"]);
    expect(rewrite(plugin)).toContain("translated(3, i)");
    // Vitest keeps transformed modules on disk under a key of the file's own
    // text; the index must be in that key, or the old rewrite is read back.
    expect(key(MESSAGE)).not.toEqual(before);
  });

  it("leaves the cache key of any other module alone", () => {
    const key = cacheKeys(i18nLocales(messages(["search_shortcut_url"])));
    expect(key("/repo/frame/src/shared/lib/translations.ts")).toEqual([undefined]);
  });
});
