import type { ReportKind } from "./report";

/*
 * Which report sheet is open, if any. Only that: what the person writes lives
 * in the sheet and goes when it closes. Nothing here is saved anywhere.
 */

let open = $state<ReportKind | null>(null);
/** The after-a-crash notice, shown until it is answered in this run. */
let crashed = $state(false);

export const pending = () => open;

export function ask(kind: ReportKind) {
  open = kind;
}

/** Closes the sheet; what was written in it is gone. */
export function close() {
  open = null;
}

/** The kind a frame command opens, or null when it opens none. */
export function kindOf(command: string): ReportKind | null {
  if (command === "report.fault") return "fault";
  if (command === "report.feature") return "feature";
  return null;
}

export const crashNotice = () => crashed;

export function showCrashNotice() {
  crashed = true;
}

/** Dismiss keeps nothing for later: native already marked this crash as told. */
export function dismissCrashNotice() {
  crashed = false;
}
