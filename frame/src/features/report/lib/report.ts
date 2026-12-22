/*
 * A fault report or a feature request, as GitHub's issue forms take it in
 * the address of their new-issue page. ro makes no request for it: the
 * person reads every character here, and only their press of "Open GitHub"
 * opens a tab at the address built below. What goes in is their own words
 * and, only when ticked, the device facts or the crash note: nothing else.
 *
 * The address names the form (`template=`), so GitHub applies the form's own
 * label ("bug" or "enhancement") for anyone. A `labels=` parameter would
 * work only for people who may label issues in the repository, so it is
 * never sent. With a form, GitHub ignores `body=`: each answer goes in the
 * form field of its id instead.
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

type IssueForm = {
  template: string;
  label: string;
  answers: readonly string[];
  version?: string;
  system?: string;
  notes?: string;
};

/**
 * The issue form each kind fills, as `.github/ISSUE_TEMPLATE` declares it:
 * the file, the label it gives, and the field id each answer goes in, in
 * the order of HEADINGS. Only a fault has fields for the device facts.
 */
export const FORMS = {
  fault: {
    template: "bug_report.yml",
    label: "bug",
    answers: ["what-happened", "expected", "steps"],
    version: "version",
    system: "os-version",
    notes: "logs",
  },
  feature: {
    template: "feature_request.yml",
    label: "enhancement",
    answers: ["proposal", "problem"],
  },
} as const satisfies Record<ReportKind, IssueForm>;

/** The facts "Add device info" adds, as the system gave them. */
export type DeviceFacts = { version: string; system: string; model?: string | null };

export type ReportDraft = {
  kind: ReportKind;
  title: string;
  /** The person's answers, one per heading. */
  answers: readonly string[];
  /** The device facts, only when ticked. A feature request has no place for them. */
  device?: DeviceFacts | null;
  /** The crash note, only when ticked. A feature request has no place for it. */
  crash?: string | null;
};

export type BuiltReport = {
  title: string;
  /** The whole report as text, under its headings: what the preview shows,
   *  and what is copied when it does not fit in a link. */
  body: string;
  url: string;
  /** The crash note was cut so the address fits. */
  shortened: boolean;
  /**
   * Even with no crash note the person's words do not fit in a link. Their
   * words are never cut: the address then carries only the form, the title
   * and the device facts, and these words, whole, go to the clipboard for
   * the person to paste. Null when everything fits in the address.
   */
  copyWords: string | null;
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

/** The device facts, only where the form has a place for them. */
function deviceOf(draft: ReportDraft): DeviceFacts | null {
  return draft.kind === "fault" ? (draft.device ?? null) : null;
}

/** The crash note, trimmed, only where the form has a place for it. */
function crashOf(draft: ReportDraft): string | null {
  return draft.kind === "fault" ? draft.crash?.trim() || null : null;
}

/** The issue's text: each answered question under its heading, then what
 *  was ticked. An unanswered question is left out. */
export function composeBody(draft: ReportDraft): string {
  const sections: string[] = [];
  HEADINGS[draft.kind].forEach((heading, at) => {
    const answer = (draft.answers[at] ?? "").trim();
    if (answer) sections.push(`### ${heading}\n\n${answer}`);
  });
  const device = deviceOf(draft);
  if (device) sections.push(`### Device\n\n${fenced(deviceText(device))}`);
  const crash = crashOf(draft);
  if (crash) sections.push(`### Crash note\n\n${fenced(crash)}`);
  return sections.join("\n\n");
}

/** The form's fields for a draft, in the order the form asks them. With
 *  `words` false only the device facts go in: the words are pasted. */
export function formFields(draft: ReportDraft, words = true): [string, string][] {
  const fields: [string, string][] = [];
  const put = (id: string, value: string | null | undefined) => {
    const text = value?.trim();
    if (text) fields.push([id, text]);
  };
  if (words)
    FORMS[draft.kind].answers.forEach((id, at) => {
      put(id, draft.answers[at]);
    });
  if (draft.kind === "fault") {
    const form = FORMS.fault;
    const device = deviceOf(draft);
    put(form.version, device?.version);
    put(form.system, device?.system);
    if (words) {
      // The form's Diagnostics box shows its text as a code block itself.
      const notes = [device?.model ? `Model: ${device.model}` : null, crashOf(draft)]
        .filter((part): part is string => !!part)
        .join("\n\n");
      put(form.notes, notes);
    }
  }
  return fields;
}

/** GitHub's new-issue address for the kind's form: the form, the title,
 *  then each field by its id, every value encoded whole. */
export function issueUrl(
  kind: ReportKind,
  title: string,
  fields: readonly [string, string][],
): string {
  const query = [
    `template=${encodeURIComponent(FORMS[kind].template)}`,
    `title=${encodeURIComponent(title)}`,
    ...fields.map(([id, value]) => `${encodeURIComponent(id)}=${encodeURIComponent(value)}`),
  ];
  return `${NEW_ISSUE}?${query.join("&")}`;
}

function assemble(draft: ReportDraft, shortened: boolean): BuiltReport {
  const title = draft.title.trim();
  return {
    title,
    body: composeBody(draft),
    url: issueUrl(draft.kind, title, formFields(draft)),
    shortened,
    copyWords: null,
  };
}

/**
 * The report exactly as it will be sent. When the address is too long the
 * crash note is cut first, by whole characters from its end, and says so.
 * The person's own words are never cut: when they alone do not fit, the
 * address carries the form without them, and the whole text is copied for
 * the person to paste (`copyWords`).
 */
export function buildReport(draft: ReportDraft, limit = URL_LIMIT): BuiltReport {
  const whole = assemble(draft, false);
  if (whole.url.length <= limit) return whole;
  const crash = crashOf(draft);
  if (crash) {
    const characters = Array.from(crash);
    const cut = (keep: number) =>
      assemble(
        { ...draft, crash: `${characters.slice(0, keep).join("").trimEnd()}\n${SHORTENED}` },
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
    if (fitted.url.length <= limit) return fitted;
  }
  // The words do not fit: they go whole, with the whole note, by the clipboard.
  const title = draft.title.trim();
  return {
    title,
    body: whole.body,
    url: issueUrl(draft.kind, title, formFields(draft, false)),
    shortened: false,
    copyWords: whole.body,
  };
}
