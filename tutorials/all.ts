/**
 * Every tutorial, in the order the site lists them. Each entry names its file, so its hash (script and narration) can
 * be read from the file itself.
 */
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { sayOf, type Tutorial } from "./kit/format.ts";
import { contentHash } from "./kit/timing.ts";
import rooms from "./rooms.ts";
import syncMacIphone from "./sync-mac-iphone.ts";

export interface Listed {
  readonly number: number;
  readonly file: string;
  readonly tutorial: Tutorial;
}

/** Set-up first; then what ro does that most browsers do not. */
const FILES: readonly (readonly [string, Tutorial])[] = [
  ["sync-mac-iphone.ts", syncMacIphone],
  ["rooms.ts", rooms],
];

export const TUTORIALS: readonly Listed[] = FILES.map(([file, tutorial], i) => ({ number: i + 1, file, tutorial }));

export const TUTORIALS_DIR = import.meta.dirname;

/** The hash of a tutorial as its file stands now. */
export async function hashOf(l: Listed): Promise<string> {
  const text = await readFile(join(TUTORIALS_DIR, l.file), "utf8");
  return contentHash(text, l.tutorial.steps.map(sayOf));
}
