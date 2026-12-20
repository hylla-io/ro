export * as reportRequest from "./lib/request.svelte";
/** Launch only: whether to show the after-a-crash notice. */
export const checkCrash = () => import("./lib/crash").then((crash) => crash.checkCrash());
export const loadReportDialog = () => import("./components/ReportDialog.svelte");
export const loadCrashNotice = () => import("./components/CrashNotice.svelte");
