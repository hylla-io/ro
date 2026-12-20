import type { WebExtensionView } from "$shared/ipc/bindings";

/** The preference that holds the person's answer: "allowed" or "refused";
 * empty until they were asked. Mirrors
 * `zephium_core::preferences::EXTENSION_UPDATE_CHECKS`. */
export const UPDATE_CHECKS = "extensions.update-checks";

/** Automatic checks send the ids of installed store extensions to Google,
 * so they run only after a yes. Mirrors the native gate. */
export const updateChecksAllowed = (setting: string) => setting === "allowed";

/** Whether to ask now: the person never answered, and something from the
 * Chrome Web Store is installed (a file install is never checked). */
export function askAboutUpdateChecks(
  setting: string,
  installed: readonly Pick<WebExtensionView, "sideloaded">[],
): boolean {
  return setting !== "allowed" && setting !== "refused" && hasStoreExtensions(installed);
}

/** Whether any installed extension came from the Chrome Web Store. */
export const hasStoreExtensions = (installed: readonly Pick<WebExtensionView, "sideloaded">[]) =>
  installed.some((extension) => !extension.sideloaded);

/** The stored answer for a yes or a no. */
export const updateChecksAnswer = (allowed: boolean) => (allowed ? "allowed" : "refused");
