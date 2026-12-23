import { expect, test } from "vitest";
import { voiceProblem } from "../lib/voice-problem";

test("a key's spent credit points at settings, by the engine's own name", () => {
  const problem = voiceProblem("out_of_credit", "open_ai");
  expect(problem.message).toContain("OpenAI");
  expect(problem.remedy).toBe("settings");
});

test("a refused key names its engine and points at settings", () => {
  expect(voiceProblem("key_refused", "groq")).toEqual({
    message: "Groq refused your key. Check it in Settings → AI.",
    remedy: "settings",
  });
});

test("a take a SOCKS proxy paused says why, not that the engine is offline", () => {
  const problem = voiceProblem("proxy_paused", "open_ai");
  expect(problem.message).toBe(
    "ro's own requests are paused while a SOCKS proxy is set in Settings.",
  );
  expect(problem.message).not.toBe(voiceProblem("offline", "open_ai").message);
});
