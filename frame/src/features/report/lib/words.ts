import type { ReportKind } from "./report";

/**
 * Every word the report form shows, handed in by the surface that holds it:
 * the Mac passes its translated catalog, the iPhone and iPad chrome its own
 * English copy. The form itself names no message catalog, so the mobile
 * chrome builds without one.
 */
export type ReportWords = {
  /** The questions, in the order of HEADINGS for each kind. */
  questions: Record<ReportKind, readonly string[]>;
  titleLabel: string;
  titleHint: string;
  titleMissing: string;
  evidence: string;
  addDevice: string;
  deviceText: string;
  deviceReading: string;
  deviceUnavailable: string;
  addCrash: string;
  crashText: string;
  /** How a screenshot joins the report on this device. */
  pictures: string;
  preview: string;
  previewTitle: string;
  previewBody: string;
  crashShortened: string;
  tooLong: string;
  githubNote: string;
  cancel: string;
  open: string;
};
