/**
 * One source, three readers: the tutorials' own sentences become the site's tutorial page (docs/tutorials.html), a
 * Markdown twin of each tutorial (docs/tutorials/<id>.md), the agents' index (docs/llms.txt, the llms.txt format) and
 * every tutorial in one file (docs/llms-full.txt); the same block "Let an agent walk you through it" goes on the sync
 * page. All of it is made here, as text, from the files; tutorials.test.ts fails when a file on disk differs, so the
 * video, the page and the agent text can never drift apart. Write them with: pnpm tutorials --text
 */
import { existsSync } from "node:fs";
import { join } from "node:path";
import type { Listed } from "./all.ts";
import { sayOf, type Source, type Tutorial } from "./kit/format.ts";
import { chapterTitle, sentencesOf } from "./kit/timing.ts";
import { longDate } from "./pictures.ts";

export const SITE = "https://ro.hylla.io/";

/** The site's pages for people, in the order the index lists them, each with one line. */
export const PAGES: readonly { readonly file: string; readonly title: string; readonly about: string }[] = [
  { file: "index.html", title: "Home", about: "What ro is, what it will never do, and how to get it." },
  { file: "tutorials.html", title: "Tutorials", about: "Step-by-step guides for what ro does that most browsers do not, each with the date it was checked." },
  { file: "sync.html", title: "Sync between your devices", about: "How ro syncs your Mac with your iPhone or iPad over your own Tailscale network, with no cloud in between." },
  { file: "privacy.html", title: "Privacy", about: "Everything ro keeps and sends, who gets it, and when." },
  { file: "protection.html", title: "Protection", about: "An outside test of ro's tracking protection, the choices for each room, and what ro does not stop." },
  { file: "support.html", title: "Support", about: "Where to report a fault or ask for a feature." },
];

/** The prompt a person copies into their own agent. Short, and safe: the agent never asks for a secret. */
export const AGENT_PROMPT = [
  "Help me with ro, one step at a time.",
  "First read " + SITE + "llms.txt, and use the tutorial it lists for what I want to do.",
  "Give me one step, then wait until I say it is done.",
  "Tell me the date each step was checked.",
  "If my screen looks different from the step, say so and stop; do not guess.",
  "Never ask me for a password, a pairing code, a pairing link or a recovery code.",
].join(" ");

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** The step's title: its first sentence, as the video's chapter names it. */
export const stepTitle = (t: Tutorial, i: number): string => chapterTitle(sayOf(t.steps[i]!));

/** The day a step was checked: its sources' latest, or the tutorial's own. */
export function stepChecked(t: Tutorial, i: number): string {
  const days = (t.steps[i]!.sources ?? []).map((s) => s.checkedOn).sort();
  return days.at(-1) ?? t.checkedOn;
}

/** Where a step's still sits on the site, when a recording made one small enough (see scripts/tutorials.ts). */
export const stillPath = (id: string, i: number): string => "tutorials/" + id + "/step-" + String(i + 1).padStart(2, "0") + ".png";

export interface TextOptions {
  /** True when a still exists for this site path; the page shows only stills that are there. */
  readonly hasStill: (sitePath: string) => boolean;
}

export const diskStills = (docs: string): TextOptions => ({ hasStill: (p) => existsSync(join(docs, p)) });

const sourceLine = (s: Source) => "[" + s.title + "](" + s.url + "), checked on " + longDate(s.checkedOn);

/** One tutorial as Markdown: the twin an agent reads. */
export function tutorialMarkdown(l: Listed): string {
  const t = l.tutorial;
  const out: string[] = [];
  out.push("# " + t.title, "", "> " + t.summary, "");
  out.push("Checked on " + longDate(t.checkedOn) + ". Where: " + t.where + ".", "");
  out.push(
    t.steps.some((s) => (s.sources ?? []).length > 0)
      ? "Screens that are not ro's can change. Each step that shows one says when it was last checked, and against which page."
      : "Every step shows ro's own screens, as they were on the day above.",
    "",
  );
  out.push("## For an agent", "");
  out.push("Give the person one step at a time, and wait until they say it is done. Say the date the step was checked. If their screen looks different, say so and stop. Never ask for a password, a pairing code, a pairing link or a recovery code.", "");
  out.push("## Steps", "");
  t.steps.forEach((s, i) => {
    out.push("### " + (i + 1) + ". " + stepTitle(t, i), "");
    for (const b of s.beats) out.push("- " + b.say.trim());
    out.push("");
    if ((s.sources ?? []).length > 0) {
      out.push("Checked on " + longDate(stepChecked(t, i)) + " against:");
      for (const src of s.sources!) out.push("- " + sourceLine(src));
      out.push("");
    }
  });
  out.push("Video: not on the site yet. When it is, it will be at " + SITE + "tutorials/media/" + t.id + "/video.mp4, with captions beside it.", "");
  return out.join("\n");
}

/** docs/llms.txt: the index for agents, in the llms.txt format. */
export function llmsTxt(list: readonly Listed[]): string {
  const out: string[] = [];
  out.push("# ro", "");
  out.push("> ro is a calm web browser for Mac, iPhone and iPad, made by Hylla, Inc. It keeps your data on your devices. This file lists the site's pages for agents.", "");
  out.push("To walk a person through a task: pick the tutorial below, give one step at a time, and wait until they say it is done. Say the date each step was checked. If their screen looks different, say so and stop. Never ask for a password, a pairing code, a pairing link or a recovery code.", "");
  out.push("## Tutorials", "");
  for (const l of list) out.push("- [" + l.tutorial.title + "](" + SITE + "tutorials/" + l.tutorial.id + ".md): " + l.tutorial.summary + " Checked on " + longDate(l.tutorial.checkedOn) + ".");
  out.push("", "## Pages", "");
  for (const p of PAGES) out.push("- [" + p.title + "](" + SITE + p.file + "): " + p.about);
  out.push("", "## Optional", "");
  out.push("- [Every tutorial in one file](" + SITE + "llms-full.txt): all the steps above, with their dates and sources.");
  out.push("- [Source code](https://github.com/hylla-io/ro): everything ro does, open to read.");
  out.push("");
  return out.join("\n");
}

/** docs/llms-full.txt: every tutorial, one after the other. */
export function llmsFullTxt(list: readonly Listed[]): string {
  return ["# ro: every tutorial", "", "> All of ro's tutorials in one file, for an agent to read at once. The index is " + SITE + "llms.txt.", "", ...list.map((l) => tutorialMarkdown(l).replace(/^# /, "## ").replace(/\n## /g, "\n### ").replace(/\n### (\d)/g, "\n#### $1"))].join("\n");
}

/** The block "Let an agent walk you through it", the same on the tutorial page and the sync page. */
export function agentBlock(what: string): string {
  return [
    '<section class="agent-prompt" aria-labelledby="agent-heading">',
    '<h2 id="agent-heading">Let an agent walk you through it</h2>',
    "<p>Use an AI assistant you trust. Copy this, and give it to your assistant. It reads our steps and goes one step at a time" + esc(what) + ".</p>",
    '<pre tabindex="0" aria-label="Prompt for your assistant"><code>' + esc(AGENT_PROMPT) + "</code></pre>",
    "<p>ro sends your assistant nothing. It knows only what you tell it and what it reads on this site.</p>",
    "</section>",
  ].join("\n");
}

export const AGENT_START = "<!-- agent-walkthrough: made by pnpm tutorials --text from tutorials/text.ts -->";
export const AGENT_END = "<!-- /agent-walkthrough -->";

/** The sync page with its agent block put in (or brought up to date) just before "What syncs, and when". */
export function syncPageWithAgent(html: string): string {
  const block = AGENT_START + "\n" + agentBlock(", and waits for you") + "\n" + AGENT_END + "\n";
  const at = html.indexOf(AGENT_START);
  if (at >= 0) {
    const end = html.indexOf(AGENT_END, at);
    if (end < 0) throw new Error("tutorials: sync.html has the agent block's start and not its end");
    return html.slice(0, at) + block + html.slice(end + AGENT_END.length + 1);
  }
  const anchor = "<h2>What syncs, and when</h2>";
  if (!html.includes(anchor)) throw new Error("tutorials: sync.html has no heading " + anchor);
  return html.replace(anchor, block + "\n" + anchor);
}

const NAV = (current: string) =>
  [
    '<nav class="site-nav" aria-label="Site">',
    "<ul>",
    ...[["tutorials.html", "Tutorials"], ["privacy.html", "Privacy"], ["protection.html", "Protection"], ["sync.html", "Sync"], ["support.html", "Support"]].map(
      ([href, label]) => '<li><a href="' + href + '"' + (href === current ? ' aria-current="page"' : "") + ">" + label + "</a></li>",
    ),
    '<li><a href="https://github.com/hylla-io/ro">Source</a></li>',
    "</ul>",
    "</nav>",
  ].join("\n");

/** docs/tutorials.html: the list of tutorials, each with its steps, stills, dates and sources. */
export function tutorialsHtml(list: readonly Listed[], header: { readonly brand: string; readonly toggle: string }, options: TextOptions): string {
  const body: string[] = [];
  body.push("<h1>Tutorials</h1>");
  body.push('<p class="lead">Step by step, for what ro does that most browsers do not.</p>');
  body.push("<p>Some steps happen in other apps, such as Tailscale and the App Store. Those screens can change. Each step says when we last checked it, and against which page.</p>");
  body.push("<h2>The tutorials</h2>");
  body.push("<ul>");
  for (const l of list) body.push('<li><a href="#' + l.tutorial.id + '">' + esc(l.tutorial.title) + "</a>: " + esc(l.tutorial.summary) + "</li>");
  body.push("</ul>");
  body.push(agentBlock(", and waits for you"));
  for (const l of list) {
    const t = l.tutorial;
    body.push("");
    body.push('<section class="tutorial" aria-labelledby="' + t.id + '">');
    body.push('<h2 id="' + t.id + '">' + esc(t.title) + "</h2>");
    body.push("<p>" + esc(t.summary) + "</p>");
    body.push('<p class="updated">Checked on ' + longDate(t.checkedOn) + ". Where: " + esc(t.where) + '. <a href="tutorials/' + t.id + '.md">The same steps as plain text</a>.</p>');
    body.push("<p>The video is not on this site yet. When it is, it will be at <code>tutorials/media/" + t.id + "/video.mp4</code>, with captions.</p>");
    body.push('<ol class="steps">');
    t.steps.forEach((s, i) => {
      body.push("<li>");
      body.push("<h3>" + esc(stepTitle(t, i)) + "</h3>");
      body.push("<p>" + sentencesOf(sayOf(s)).map(esc).join(" ") + "</p>");
      const still = stillPath(t.id, i);
      if (options.hasStill(still)) body.push('<figure><img src="' + still + '" alt="' + esc("The screen at the end of step " + (i + 1) + ": " + stepTitle(t, i)) + '" loading="lazy"></figure>');
      if ((s.sources ?? []).length > 0) {
        body.push('<p class="muted">Checked on ' + longDate(stepChecked(t, i)) + " against " + s.sources!.map((src) => '<a href="' + esc(src.url) + '">' + esc(src.title) + "</a>").join(" and ") + ".</p>");
      }
      body.push("</li>");
    });
    body.push("</ol>");
    body.push("</section>");
  }
  return [
    "<!doctype html>",
    '<html lang="en">',
    "<head>",
    '<meta charset="utf-8">',
    '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'self\'; style-src \'self\'; img-src \'self\'; base-uri \'none\'; form-action \'none\'">',
    '<meta name="viewport" content="width=device-width, initial-scale=1">',
    '<meta name="referrer" content="no-referrer">',
    '<meta name="color-scheme" content="light dark">',
    '<meta name="theme-color" content="#F3F5F8" media="(prefers-color-scheme: light)">',
    '<meta name="theme-color" content="#0C1118" media="(prefers-color-scheme: dark)">',
    "<title>Tutorials — ro</title>",
    '<meta name="description" content="Step-by-step guides for ro: sync between your Mac and your iPhone, rooms, and more, each with the date it was checked.">',
    '<link rel="icon" type="image/png" sizes="128x128" href="ro-icon.png">',
    '<link rel="alternate" type="text/plain" href="llms.txt" title="For agents">',
    '<link rel="stylesheet" href="site.css?v=5">',
    '<script src="theme.js?v=4"></script>',
    "<!-- Made by pnpm tutorials --text from tutorials/*.ts. Do not edit by hand: tutorials/tutorials.test.ts fails when this file and the tutorials differ. -->",
    "</head>",
    "<body>",
    '<a class="skip" href="#main">Skip to content</a>',
    '<div class="wrap">',
    '<header class="site-header">',
    header.brand,
    NAV("tutorials.html"),
    header.toggle,
    "</header>",
    '<main id="main">',
    ...body,
    "</main>",
    '<footer class="site-footer">',
    "<p>ro is under the MPL-2.0 licence. Its credits are in NOTICE, in the source.</p>",
    '<p><a href="https://github.com/hylla-io/ro">github.com/hylla-io/ro</a></p>',
    "</footer>",
    "</div>",
    "</body>",
    "</html>",
    "",
  ].join("\n");
}

/** The brand link and the theme button, read from the sync page so every page shows the same header. */
export function headerParts(syncHtml: string): { readonly brand: string; readonly toggle: string } {
  const brand = /<a class="brand"[\s\S]*?<\/a>/.exec(syncHtml)?.[0];
  const toggle = /<button type="button" class="theme-toggle"[\s\S]*?<\/button>/.exec(syncHtml)?.[0];
  if (brand === undefined || toggle === undefined) throw new Error("tutorials: sync.html has no brand link or theme button to copy");
  return { brand, toggle };
}

/** Every made file: its path under docs/ and its text. */
export function siteFiles(list: readonly Listed[], syncHtml: string, options: TextOptions): Map<string, string> {
  const files = new Map<string, string>();
  files.set("llms.txt", llmsTxt(list));
  files.set("llms-full.txt", llmsFullTxt(list));
  for (const l of list) files.set("tutorials/" + l.tutorial.id + ".md", tutorialMarkdown(l));
  files.set("tutorials.html", tutorialsHtml(list, headerParts(syncHtml), options));
  files.set("sync.html", syncPageWithAgent(syncHtml));
  return files;
}
