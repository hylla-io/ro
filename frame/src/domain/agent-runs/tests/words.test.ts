import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { RunWord } from "$shared/ipc/bindings";
import { claims } from "$shared/lib/tests/names";
import { leftText, notSentText, outcomeText, placeText, runText } from "../words";
import { costText, moneyText } from "$shared/lib/run-cost";
import { aRun, ended, found, reason } from "$shared/lib/tests/agent-runs";

const messages = new URL("../../../../messages/", import.meta.url);
const languages = readdirSync(messages).map((name) => ({
  name,
  text: JSON.parse(readFileSync(new URL(name, messages), "utf8")) as Record<string, string>,
}));

/** The words as Rust writes them: the list a person can ever meet. */
const bindings = readFileSync(new URL("../../../shared/ipc/bindings.ts", import.meta.url), "utf8");
const union = bindings.slice(bindings.indexOf("export type RunWord ="));
const words = [...union.slice(0, union.indexOf(";")).matchAll(/"([a-z_]+)"/gu)].map(
  (match) => match[1] as RunWord,
);

describe("work sent to the first computer, in words", () => {
  it("has a sentence of its own for every word in every language", () => {
    expect(words).toHaveLength(60);
    expect(languages).toHaveLength(13);
    for (const { name, text } of languages) {
      const said = words.map((word) => text[`agent_run_${word}`]);
      expect(said.every(Boolean), name).toBe(true);
      // One may repeat another only where the plain facts are the same.
      expect(new Set(said).size, name).toBeGreaterThanOrEqual(words.length - 1);
    }
  });

  it("says that a request that never started cost nothing", () => {
    expect(notSentText(reason("unreachable"), "my-mac")).toBe(
      "This was not sent. Nothing ran and it cost nothing. my-mac did not answer. Check that it is awake, with ro open and Tailscale on.",
    );
    for (const word of words.filter((word) => word.startsWith("refused_")))
      expect(runText(ended(word))).toContain("my-mac did not start it. It cost nothing.");
  });

  it("does not say so of an earlier try, which may have cost something", () => {
    const again = ended("refused_busy", { attempt: 2 });
    expect(runText(again)).toContain("my-mac did not start this try.");
    expect(runText(again)).not.toContain("nothing");
    expect(outcomeText(reason("unreachable"), again)).not.toContain("cost nothing");
  });

  it("does not claim that a request that may still run was not sent", () => {
    expect(notSentText(reason("still_asked"), "my-mac")).toBe(
      "You already sent this request, and it may still be running. A second one was not started.",
    );
    expect(notSentText("unknown", "my-mac")).toContain("cannot tell");
  });

  it("never says that work started before the other computer did", () => {
    for (const phase of ["no_word_yet", "stopping", "fetching"] as const)
      expect(runText(aRun({ phase }))).not.toMatch(/\bstarted\b/u);
    expect(outcomeText("asked_again", aRun())).toBe("Asked my-mac again.");
    expect(outcomeText("was_done", aRun())).toContain("Nothing new was started");
    expect(outcomeText(reason("again_no_word"), aRun())).toContain("or the work is still running");
  });

  it("names the clock only when the clock may be it", () => {
    const hint = "The clock of one of the two computers may be wrong.";
    expect(
      runText(ended("stopped_alone", { reason: reason("stopped_alone", { clock: true }) })),
    ).toContain(hint);
    expect(runText(ended("stopped_alone"))).not.toContain(hint);
  });

  it("changes its sentence with the run and not with the minutes", () => {
    const later = aRun({ again: { kind: "after", ms: 60_000 } });
    expect(runText(later)).toBe(runText(aRun()));
    expect(leftText(aRun())).toBe("It can take up to 25 minutes more.");
    expect(leftText(later)).toBe("It can take up to 1 minute more.");
    expect(leftText(aRun({ again: { kind: "after", ms: 61_000 } }))).toContain("2 minutes");
    expect(leftText(found())).toBeNull();
  });

  it("says what is set aside apart from what was spent", () => {
    expect(costText(aRun().cost, "my-mac")).toBe("Up to $0.50 is set aside.");
    expect(costText(found().cost, "my-mac")).toBe("Cost: $0.04, as my-mac counted it.");
    expect(costText({ kind: "unknown" }, "my-mac")).toBe("The cost is not known.");
    expect(moneyText(1)).toBe("less than $0.01");
    expect(moneyText(0)).toBe("$0.00");
  });

  it("marks a name the other computer gave itself", () => {
    expect(placeText(aRun({ name: claims("my-mac") }))).toBe(
      "On “my-mac” (calls itself so): working",
    );
    expect(placeText(aRun({ name: null }))).toBe("On Unnamed computer: working");
  });

  it("tells in a word whether a run was refused, stopped or failed", () => {
    expect(placeText(ended("refused_busy"))).toBe("On my-mac: not started");
    expect(placeText(ended("stopped_slept"))).toBe("On my-mac: stopped");
    expect(placeText(ended("failed_model"))).toBe("On my-mac: failed");
    expect(placeText(ended("no_word"))).toBe("On my-mac: ended");
  });

  it("offers to try again a silent run only when that can be done", () => {
    expect(runText(ended("no_word"))).toContain("If you try again, ro asks my-mac first");
    for (const word of ["text_gone", "was_stopped"] as const)
      expect(runText(ended("no_word", { again: { kind: "never", word } }))).toBe(
        "my-mac never said how this ended, and its time is over. You can let it go.",
      );
  });

  it("sends nobody to a button that a sheet does not have", () => {
    for (const word of words.filter((word) => word.startsWith("refused_")))
      expect(runText(ended(word))).not.toMatch(/run it here/iu);
  });
});
