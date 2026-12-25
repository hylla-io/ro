import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";

type Messages = Record<string, string>;

const placeholders = (text: string) =>
  [...new Set(text.match(/\{\w+\}/gu) ?? [])].sort().join(" ") || "none";

/** How one language's messages differ from English: keys and `{placeholders}`. */
export function parityProblems(locale: string, english: Messages, messages: Messages): string[] {
  const missing = Object.keys(english)
    .filter((key) => !Object.hasOwn(messages, key))
    .map((key) => `${locale}: missing ${key}`);
  const other = Object.entries(messages).flatMap(([key, text]) => {
    if (!Object.hasOwn(english, key)) return [`${locale}: ${key} is not in en.json`];
    const want = placeholders(english[key]!);
    const have = placeholders(text);
    return want === have ? [] : [`${locale}: ${key} has placeholders ${have}, en.json has ${want}`];
  });
  return [...missing, ...other];
}

/** Every message file in `folder` against its `en.json`. */
export function folderProblems(folder: URL): string[] {
  const read = (name: string): Messages =>
    JSON.parse(readFileSync(new URL(name, folder), "utf8")) as Messages;
  const english = read("en.json");
  return readdirSync(fileURLToPath(folder))
    .filter((name) => name.endsWith(".json") && name !== "en.json")
    .sort()
    .flatMap((name) => parityProblems(name.slice(0, -".json".length), english, read(name)));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const problems = folderProblems(new URL("./messages/", import.meta.url));
  if (problems.length) {
    console.error(problems.join("\n"));
    process.exitCode = 1;
  }
}
