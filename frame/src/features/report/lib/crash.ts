import { commands } from "$shared/ipc/bindings";
import { showCrashNotice } from "./request.svelte";

/**
 * Asks native once, at launch, whether ro stopped on a fault last time.
 * Native answers yes once per crash; a failed ask shows nothing.
 */
export async function checkCrash(): Promise<void> {
  try {
    if (await commands.reportCrashNotice()) showCrashNotice();
  } catch {
    // No answer: no notice.
  }
}
