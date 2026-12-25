import { describe, expect, it } from "vitest";
import { parityProblems } from "./i18n-parity.ts";

const english = { open: "Open {name}", close: "Close" };

describe("i18n-parity", () => {
  it.each([
    ["the same keys and placeholders", { open: "{name} öffnen", close: "Zu" }, []],
    ["a missing key", { open: "{name} öffnen" }, ["de: missing close"]],
    [
      "a key English no longer has",
      { open: "{name} öffnen", close: "Zu", old: "Alt" },
      ["de: old is not in en.json"],
    ],
    [
      "a renamed placeholder",
      { open: "{nom} öffnen", close: "Zu" },
      ["de: open has placeholders {nom}, en.json has {name}"],
    ],
    [
      "a dropped placeholder",
      { open: "Öffnen", close: "Zu" },
      ["de: open has placeholders none, en.json has {name}"],
    ],
  ])("reports %s", (_, messages, problems) => {
    expect(parityProblems("de", english, messages)).toEqual(problems);
  });
});
