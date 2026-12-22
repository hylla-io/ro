import { globSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import { playwright } from "@vitest/browser-playwright";
import { webkit } from "playwright";
import tailwindcss from "@tailwindcss/vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { alias } from "./aliases.ts";
import { i18nLocales } from "./i18n-locales.ts";
import { benchPhotos, webkitFootprint } from "./vitest.bench-commands.ts";

// Icons are imported one module each, and Vite meets each only when a test
// first reaches it. On a cold cache (every CI runner) that re-optimises the
// dependencies mid-run and reloads the page under the running tests, so the
// whole set is named up front.
const icons = [
  ...new Set(
    globSync("src/**/*.{ts,svelte}").flatMap((file) =>
      [...readFileSync(file, "utf8").matchAll(/["'](@hugeicons\/core-free-icons\/\w+)["']/gu)].map(
        (match) => match[1]!,
      ),
    ),
  ),
].sort();

const componentBrowser =
  process.env.RO_COMPONENT_BROWSER === "chromium" || process.env.RO_COMPONENT_BROWSER === "webkit"
    ? process.env.RO_COMPONENT_BROWSER
    : process.platform === "darwin"
      ? "webkit"
      : "chromium";

// WebKit on a Mac lets Tab reach buttons, checkboxes and links only when the
// Mac's "Keyboard navigation" setting is on. It is off on the CI runner and on
// a new Mac, so the suite pins it off for its own browser: a keyboard test then
// passes or fails the same on every Mac. Tests walk controls with pressTab() from
// src/shared/testing/keyboard.ts, which presses Option-Tab as a person would.
const keyboardNavigationOff =
  componentBrowser === "webkit" && process.platform === "darwin"
    ? {
        executablePath: fileURLToPath(
          new URL("./scripts/webkit-keyboard-navigation-off.sh", import.meta.url),
        ),
        env: Object.fromEntries(
          Object.entries({ ...process.env, RO_WEBKIT: webkit.executablePath() }).filter(
            (entry): entry is [string, string] => entry[1] !== undefined,
          ),
        ),
      }
    : {};

export default defineConfig({
  test: {
    projects: [
      {
        resolve: { alias },
        plugins: [svelte(), i18nLocales()],
        test: {
          name: "unit",
          environment: "node",
          setupFiles: ["./vitest.setup.ts"],
          include: ["src/**/*.test.ts", "*.test.ts"],
          exclude: ["**/*.component.test.ts"],
          restoreMocks: true,
          unstubGlobals: true,
        },
      },
      {
        resolve: { alias },
        plugins: [svelte(), tailwindcss(), i18nLocales()],
        optimizeDeps: {
          include: [
            "@xyflow/svelte",
            "elkjs/lib/elk-worker.min.js",
            "@tiptap/core",
            "@tiptap/extension-document",
            "@tiptap/extension-paragraph",
            "@tiptap/extension-text",
            "@tiptap/extension-heading",
            "@tiptap/extension-bold",
            "@tiptap/extension-italic",
            "@tiptap/extension-code",
            "@tiptap/extension-bullet-list",
            "@tiptap/extension-ordered-list",
            "@tiptap/extension-list-item",
            "@tiptap/extension-blockquote",
            "@tiptap/extension-code-block",
            "@tiptap/extension-hard-break",
            "@tiptap/extension-strike",
            "@tiptap/extension-horizontal-rule",
            "@tiptap/pm/history",
            "@tiptap/pm/model",
            "@tiptap/pm/state",
            "@tiptap/pm/view",
            "marked",
            "@hugeicons/core-free-icons",
            ...icons,
          ],
        },
        test: {
          name: "component",
          provide: {
            privilegedPermissionsPolicy:
              /const PRIVILEGED_PERMISSIONS_POLICY: &str = "([^"]+)";/u.exec(
                readFileSync(new URL("../desktop/src/lib.rs", import.meta.url), "utf8"),
              )?.[1] ?? "",
            formSubmitRuntime: readFileSync(
              new URL("../crates/ro-engine/src/platform/form_submit_observer.js", import.meta.url),
              "utf8",
            ),
            formActionRuntime: readFileSync(
              new URL(
                "../crates/ro-engine/src/platform/macos/agentic_form_diagnostic_probe.js",
                import.meta.url,
              ),
              "utf8",
            ),
            formOracleRuntime: readFileSync(
              new URL("../crates/ro-engine/src/host/work_form_oracle.js", import.meta.url),
              "utf8",
            ),
            pixelPrivacyRuntime: readFileSync(
              new URL("../crates/ro-agentic/assets/semantic-pixel-privacy-v1.js", import.meta.url),
              "utf8",
            ),
            semanticMediaRuntime:
              readFileSync(
                new URL("../crates/ro-agentic/assets/semantic-record-media-v1.js", import.meta.url),
                "utf8",
              ) +
              readFileSync(
                new URL("../crates/ro-agentic/assets/semantic-runtime-v1.js", import.meta.url),
                "utf8",
              ),
            humanWallSurvey: readFileSync(
              new URL("../crates/ro-agentic/assets/work-human-wall-v1.js", import.meta.url),
              "utf8",
            ),
            autofillNextSource: readFileSync(
              new URL("../crates/ro-engine/src/platform/macos/autofill_next.js", import.meta.url),
              "utf8",
            ),
            addressFillSource: readFileSync(
              new URL("../crates/ro-engine/src/platform/macos/address_fill.js", import.meta.url),
              "utf8",
            ),
            contentStyleSource: readFileSync(
              new URL("../crates/ro-engine/src/host/content_style.js", import.meta.url),
              "utf8",
            ),
            packagedStylePolicy: {
              styleSource: JSON.parse(
                readFileSync(new URL("../desktop/tauri.conf.json", import.meta.url), "utf8"),
              ).app.security.csp["style-src"] as string,
              // Match the HTML style elements to which Tauri adds nonce sources.
              inlineStyleCount: ["./browser.html", "./panel.html", "./mini.html"].reduce(
                (count, path) =>
                  count +
                  (readFileSync(new URL(path, import.meta.url), "utf8").match(/<style(?:\s|>)/giu)
                    ?.length ?? 0),
                0,
              ),
            },
          },
          setupFiles: ["./vitest.component.setup.ts"],
          include: ["src/**/*.component.test.ts"],
          // Playwright retires the oldest of 10,000 live requests. Parallel
          // files flood that window while a slow manual mock is still being
          // resolved, and its route is collected before it can be fulfilled.
          fileParallelism: false,
          browser: {
            enabled: true,
            headless: true,
            screenshotFailures: false,
            // Vitest 5 matches locator text whole and case-sensitive by
            // default; the suites were written against the partial match
            // Vitest 4 made, negative checks included, so they keep it.
            locators: { exact: false },
            commands: { benchPhotos, webkitFootprint },
            // Retina is the display this chrome is drawn for, and the one
            // where a radius or a hairline can actually be judged. Dates and
            // amounts follow the browser's locale, which is the machine's own
            // (en-GB writes "13 Oct"), so the suites read one fixed locale.
            provider: playwright({
              launchOptions: keyboardNavigationOff,
              contextOptions: { deviceScaleFactor: 2, locale: "en-US" },
            }),
            instances: [{ browser: componentBrowser }],
          },
        },
      },
    ],
  },
});
