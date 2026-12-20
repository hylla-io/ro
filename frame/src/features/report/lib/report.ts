/*
 * A fault report or a feature suggestion, as GitHub's new-issue page takes it
 * in its address. ro makes no request for it: the person reads every
 * character here, and only their press of "Open GitHub" opens a tab at the
 * address built below. What goes in is their own words and, only when ticked,
 * the device facts or the crash note: nothing else.
 */

export type ReportKind = "fault" | "feature";

/** Where a new issue is written. GitHub asks for the person's account there. */
export const NEW_ISSUE = "https://github.com/hylla-io/ro/issues/new";

/** Under the 8 KiB a tab's address may carry, with room to spare. */
export const URL_LIMIT = 7000;

/** Said in the body where the crash note was cut to fit. */
export const SHORTENED = "[shortened to fit in a link]";

/** The questions in the order they are asked; the body's headings, in
 *  English for whoever reads the issue. */
export const HEADINGS: Record<ReportKind, readonly string[]> = {
  fault: ["What happened?", "What did you expect?", "How can we make it happen again?"],
  feature: ["What do you want to do?", "Why?"],
};

/** The facts "Add device info" adds, as the system gave them. */
export type DeviceFacts = { version: string; system: string; model?: string | null };

export type ReportDraft = {
  kind: ReportKind;
  title: string;
  /** The person's answers, one per heading. */
  answers: readonly string[];
  /** The device facts' text, only when ticked. */
  device?: string | null;
  /** The crash note, only when ticked. */
  crash?: string | null;
};

export type BuiltReport = {
  title: string;
  body: string;
  url: string;
  /** The crash note was cut so the address fits. */
  shortened: boolean;
  /** Even with no crash note the address does not fit: the person's own
   *  words are never cut, so nothing opens until they are shorter. */
  tooLong: boolean;
};

const TITLE_LENGTH = 80;

/** The first line of the first answer, as a title: one line, not too long. */
export function deriveTitle(answer: string): string {
  const line =
    answer
      .split(/\r?\n/u)
      .map((text) => text.replace(/\s+/gu, " ").trim())
      .find((text) => text !== "") ?? "";
  const characters = Array.from(line);
  return characters.length <= TITLE_LENGTH
    ? line
    : `${characters
        .slice(0, TITLE_LENGTH - 1)
        .join("")
        .trimEnd()}…`;
}

/** The lines "Add device info" adds: the release, the system, the model. */
export function deviceText(facts: DeviceFacts): string {
  const lines = [`ro version: ${facts.version}`, `System: ${facts.system}`];
  if (facts.model) lines.push(`Model: ${facts.model}`);
  return lines.join("\n");
}

/** A fence longer than any run of backticks in the text, so the text
 *  cannot close it. */
function fenced(text: string): string {
  const longest = Math.max(0, ...Array.from(text.matchAll(/`+/gu), (run) => run[0].length));
  const fence = "`".repeat(Math.max(3, longest + 1));
  return `${fence}\n${text}\n${fence}`;
}

/** The issue's body: each answered question under its heading, then what
 *  was ticked. An unanswered question is left out. */
export function composeBody(draft: ReportDraft): string {
  const sections: string[] = [];
  HEADINGS[draft.kind].forEach((heading, at) => {
    const answer = (draft.answers[at] ?? "").trim();
    if (answer) sections.push(`### ${heading}\n\n${answer}`);
  });
  const device = draft.device?.trim();
  if (device) sections.push(`### Device\n\n${fenced(device)}`);
  const crash = draft.crash?.trim();
  if (crash) sections.push(`### Crash note\n\n${fenced(crash)}`);
  return sections.join("\n\n");
}

/** GitHub's new-issue address with the title, the body and the label. */
export function issueUrl(kind: ReportKind, title: string, body: string): string {
  const query = [
    `title=${encodeURIComponent(title)}`,
    `body=${encodeURIComponent(body)}`,
    `labels=${kind}`,
  ];
  return `${NEW_ISSUE}?${query.join("&")}`;
}

function assemble(draft: ReportDraft, shortened: boolean): BuiltReport {
  const title = draft.title.trim();
  const body = composeBody(draft);
  const url = issueUrl(draft.kind, title, body);
  return { title, body, url, shortened, tooLong: url.length > URL_LIMIT };
}

/**
 * The report exactly as it will be sent. When the address is too long the
 * crash note is cut first, by whole characters from its end, and says so;
 * the person's own words are never cut.
 */
export function buildReport(draft: ReportDraft, limit = URL_LIMIT): BuiltReport {
  const whole = assemble(draft, false);
  const crash = draft.crash?.trim();
  if (whole.url.length <= limit || !crash) return { ...whole, tooLong: whole.url.length > limit };
  const characters = Array.from(crash);
  const cut = (keep: number) =>
    assemble(
      {
        ...draft,
        crash: `${characters.slice(0, keep).join("").trimEnd()}\n${SHORTENED}`,
      },
      true,
    );
  // The longest start of the note that still fits.
  let low = 0;
  let high = characters.length - 1;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (cut(middle).url.length <= limit) low = middle;
    else high = middle - 1;
  }
  const fitted = cut(low);
  if (fitted.url.length <= limit) return { ...fitted, tooLong: false };
  // Even an empty note does not fit: the note goes, and the words decide.
  const without = assemble({ ...draft, crash: null }, true);
  return { ...without, tooLong: without.url.length > limit };
}
