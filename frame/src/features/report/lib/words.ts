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
  /** The picture's group, and how a picture joins it on this device. */
  picture: string;
  pictureAdd: string;
  pictureHint: string;
  pictureAlt: string;
  pictureRemove: string;
  pictureAdded: string;
  pictureRemoved: string;
  /** What happens to the picture: copied on Open GitHub, never uploaded. */
  pictureNote: string;
  pictureUnreadable: string;
  pictureTooBig: string;
  preview: string;
  previewTitle: string;
  previewBody: string;
  crashShortened: string;
  /** The words do not fit in a link: they are copied instead. */
  tooLong: string;
  githubNote: string;
  cancel: string;
  open: string;
  /** After Open GitHub, while something waits to be pasted there. */
  pasteTitle: string;
  pastePicture: string;
  pasteWords: string;
  pasteBoth: string;
  copyFailed: string;
  copyPicture: string;
  copyWords: string;
  copied: string;
  done: string;
};
