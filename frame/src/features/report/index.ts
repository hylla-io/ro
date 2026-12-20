export * as reportRequest from "./lib/request.svelte";
export { deviceText, type ReportKind } from "./lib/report";
/** Launch only: whether to show the after-a-crash notice. */
export const checkCrash = () => import("./lib/crash").then((crash) => crash.checkCrash());
export const loadReportDialog = () => import("./components/ReportDialog.svelte");
export const loadCrashNotice = () => import("./components/CrashNotice.svelte");
export const loadReportForm = () => import("./components/ReportForm.svelte");
