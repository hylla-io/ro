import { readFileSync, statSync } from "node:fs";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";

const MESSAGE = /[\\/]src[\\/]shared[\\/]i18n[\\/]messages[\\/](\w+)\.js$/u;

/**
 * Paraglide compiles English only, so no screen carries every language. Each
 * message is rewritten to read the loaded translation first, by its index in
 * `messages/en.json`; a language's dictionary is a lazy chunk of strings in
 * that order (see `$shared/lib/locale.svelte`).
 *
 * A message's own file does not change when a key is added before it in
 * `en.json`, yet its index does. So the index is part of every cache that
 * keeps a rewritten message: the dev server's module graph (`en.json` is a
 * watched dependency of each message) and Vitest's module cache on disk (the
 * index is part of its key). Without that, a cached message reads another
 * message's translation.
 */
export function i18nLocales(messages = new URL("./messages/", import.meta.url)): Plugin {
  const english = fileURLToPath(new URL("en.json", messages));
  const keys = (): string[] => Object.keys(JSON.parse(readFileSync(english, "utf8")));
  let index: { stamp: string; at: Map<string, number> } | null = null;
  const indexOf = (key: string) => {
    const { mtimeMs, size } = statSync(english);
    const stamp = `${mtimeMs}:${size}`;
    if (index?.stamp !== stamp)
      index = { stamp, at: new Map(keys().map((name, at) => [name, at])) };
    return index.at.get(key);
  };
  return {
    name: "zephium-i18n-locales",
    enforce: "pre",
    configureVitest({ defineCacheKeyGenerator }) {
      defineCacheKeyGenerator(({ id }) => {
        const key = MESSAGE.exec(id)?.[1];
        return key === undefined ? undefined : `i18n-locales:${indexOf(key) ?? "none"}`;
      });
    },
    resolveId(source) {
      if (!source.endsWith(".json?dictionary")) return null;
      return `\0dictionary:${basename(source.slice(0, -".json?dictionary".length))}`;
    },
    load(id) {
      if (!id.startsWith("\0dictionary:")) return null;
      const locale = id.slice("\0dictionary:".length);
      const file = fileURLToPath(new URL(`${locale}.json`, messages));
      this.addWatchFile(file);
      this.addWatchFile(english);
      const strings: Record<string, string> = JSON.parse(readFileSync(file, "utf8"));
      return `export default ${JSON.stringify(keys().map((key) => strings[key] ?? null))};`;
    },
    transform(code, id) {
      const key = MESSAGE.exec(id)?.[1];
      const at = key === undefined ? undefined : indexOf(key);
      if (key === undefined || at === undefined) return null;
      this.addWatchFile(english);
      // Paraglide inlines the one English body into the exported message:
      // its first return gives the loaded translation first.
      const body = /(\(\((\w+)(?: = \{\})?, options = \{\}\) => \{\n(?:\t.*\n)*?\t)return /u;
      if (!body.test(code))
        this.error(`i18n-locales: message ${key} has a shape this transform does not know`);
      return {
        code:
          `import { translated } from "$shared/lib/translations";\n` +
          code.replace(
            body,
            (_, head: string, inputs: string) => `${head}return translated(${at}, ${inputs}) ?? `,
          ),
        map: null,
      };
    },
  };
}
