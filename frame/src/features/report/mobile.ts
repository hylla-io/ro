/*
 * The report API the iOS chrome may import. It reaches no desktop command,
 * no desktop sheet and no message catalog: the mobile chrome builds on its
 * own, without the frame's generated Paraglide messages, and brings its own
 * English words (ReportWords).
 */
export type { DeviceFacts, ReportKind } from "./lib/report";
export type { ReportWords } from "./lib/words";
export const loadReportForm = () => import("./components/ReportForm.svelte");
