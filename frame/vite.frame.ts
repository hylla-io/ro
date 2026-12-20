import { fileURLToPath } from "node:url";
import type { Rolldown, UserConfig } from "vite";
import { alias } from "./aliases.ts";
import { i18nLocales } from "./i18n-locales.ts";
import { bootstrapReport, type Page } from "./bootstrap-report.ts";
import { paraglideVitePlugin } from "@inlang/paraglide-js";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";

/**
 * Names the modules that one page loads at startup and its lazy destinations
 * load again: every route to them, static or lazy, starts at that page's HTML
 * entry, and at least one passes through a lazy import. Any other module gets
 * no name and keeps the default chunking.
 *
 * The routes come from the module graph before tree shaking, so a module can
 * look reachable from another page when it is not. That errs toward leaving a
 * module to the default chunking, never toward sharing a page's code.
 */
function sharedWithLazy(page: Page): Rolldown.CodeSplittingNameFunction {
  const parents = new Map<string, readonly string[]>();
  const lazy = new Set<string>();
  return (id, ctx) => {
    const roots = new Set<string>();
    const seen = new Set<string>([id]);
    const queue = [id];
    for (let next = queue.pop(); next !== undefined; next = queue.pop()) {
      const root = /[\\/]([a-z]+)\.html$/u.exec(next)?.[1];
      if (root) roots.add(root);
      let up = parents.get(next);
      if (!up) {
        const info = ctx.getModuleInfo(next);
        up = [...(info?.importers ?? []), ...(info?.dynamicImporters ?? [])];
        parents.set(next, up);
        if (info?.dynamicImporters.length) lazy.add(next);
      }
      for (const parent of up) {
        if (seen.has(parent)) continue;
        seen.add(parent);
        queue.push(parent);
      }
    }
    const onlyPage = roots.size === 1 && roots.has(page);
    return onlyPage && [...seen].some((module) => lazy.has(module)) ? `${page}-shared` : null;
  };
}

/**
 * One build of the frame. The browser and the launcher share a graph, so
 * their common code is fetched once. Onboarding is built on its own: sharing
 * a graph with the browser would split code out of the browser's own chunks
 * and cost every launch requests that only a first run needs.
 */
export function frameConfig(pages: readonly Page[]): UserConfig {
  const later = !pages.includes("browser");
  return {
    appType: "mpa",
    resolve: { alias },
    plugins: [
      bootstrapReport(pages),
      paraglideVitePlugin({
        project: "./project.inlang",
        outdir: "./src/shared/i18n",
        emitTsDeclarations: true,
        strategy: ["baseLocale"],
        // One file per message, as the CLI writes: `i18nLocales` rewrites each.
        outputStructure: "message-modules",
      }),
      i18nLocales(),
      svelte(),
      tailwindcss(),
    ],
    clearScreen: false,
    // Scan every source up front. Crawling from the pages alone misses
    // dependencies that only lazy views import, such as the editor; Vite then
    // re-bundles when one is first opened, and the already-open page is left
    // requesting stale modules that answer 504 until it reloads.
    optimizeDeps: {
      entries: [
        "browser.html",
        "panel.html",
        "mini.html",
        "onboarding.html",
        "src/**/*.svelte",
        "src/**/*.ts",
        "!src/**/*.d.ts",
        "!src/**/tests/**",
      ],
    },
    server: {
      port: 1420,
      strictPort: true,
    },
    // A later build adds to the first one's output instead of replacing it.
    publicDir: later ? false : undefined,
    build: {
      emptyOutDir: !later,
      target: "es2022",
      // Bundled assets have no network latency. Eagerly preloading the whole
      // module graph can overflow the native protocol's 32-request admission
      // limit before the main stylesheet loads. Native module imports schedule
      // their dependencies; Vite still loads CSS before each lazy destination.
      modulePreload: false,
      rolldownOptions: {
        output: {
          // Bound the native custom-protocol startup burst without making lazy
          // tools load the entire initial UI. Translation chunks follow their
          // consumers; only small shared controls and runtimes are consolidated.
          codeSplitting: {
            groups: [
              {
                name: "messages",
                test: /[\\/]src[\\/]shared[\\/]i18n[\\/]/u,
                entriesAware: true,
                entriesAwareMergeThreshold: 0,
              },
              {
                // The icon package ships one module per icon; unbundled, the
                // startup icons would each add a request at launch.
                name: "icons",
                test: /[\\/]@hugeicons[\\/]core-free-icons[\\/]/u,
                tags: ["$initial"],
              },
              {
                // Every privileged page draws these; the error boundary rides
                // along so each page loads it without a request of its own.
                name: "ui-core",
                test: /[\\/]src[\\/]shared[\\/]ui[\\/](Icon|Button|FavIcon|RenderBoundary)[\\/]/u,
                tags: ["$initial"],
              },
              {
                name: "chrome-shared",
                priority: 2,
                // Preferences are read by lazy destinations too; kept here they
                // never make a destination import the browser entry. Every
                // privileged page reads the look and language, so those stay
                // in this one chunk rather than splitting per set of pages.
                test: /[\\/]src[\\/](?:shared[\\/](ipc[\\/]|platform\.ts|lib[\\/](?:motion\.ts|locale\.svelte\.ts)|i18n[\\/]runtime\.js)|domain[\\/](?:preferences|appearance)[\\/])|[\\/]@tauri-apps[\\/]api[\\/](?:window|dpi|image)\.js$/u,
                tags: ["$initial"],
              },
              {
                // Browser code that its startup and its lazy destinations
                // both use. Rolldown folds such code into the entry chunk only
                // when its merge order happens to allow it, and with groups
                // it never retries a refused merge, so each module could ship
                // as a startup file of its own. One chunk keeps the count
                // fixed, and a destination imports it instead of the entry.
                // Code a side window can reach is never named here, and the
                // group pulls in no dependencies, so the launcher and mini
                // windows never load this chunk.
                name: sharedWithLazy("browser"),
                debugName: "browser-shared",
                tags: ["$initial"],
                includeDependenciesRecursively: false,
              },
            ],
          },
        },
        input: Object.fromEntries(
          pages.map((page) => [page, fileURLToPath(new URL(`./${page}.html`, import.meta.url))]),
        ),
      },
    },
  };
}
