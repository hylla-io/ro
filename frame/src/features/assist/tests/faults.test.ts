import { expect, test } from "vitest";
import type { WorkModelFaultV1 } from "$shared/ipc/bindings";
import { availabilityView, faultView } from "../lib/faults";

const model = (fault: WorkModelFaultV1, retry_after_ms: number | null = null) =>
  faultView({ reason: "model", fault, retry_after_ms });

test("a provider out of credit sends the person to Settings → AI, not to retry", () => {
  const view = model("provider_credit");
  expect(view.fix?.command).toBe("settings.ai");
  expect(view.retry).toBe("no");
});

test("a rate limit waits, then offers the same question again", () => {
  expect(model("rate_limited", 12_000)).toMatchObject({ retry: "wait", fix: null, wait: 12 });
});

test("a missing or refused key leads to Settings → AI", () => {
  expect(model("missing_key").fix?.command).toBe("settings.ai");
  expect(model("key_refused").fix?.command).toBe("settings.ai");
  expect(faultView({ reason: "no_model" }).fix?.command).toBe("settings.ai");
});

test("a request over the provider plan's per-minute limit is not retried", () => {
  expect(model("plan_limit")).toMatchObject({ retry: "no", fix: { command: "settings.ai" } });
});

test("a page that changed may be asked again; no selection may not", () => {
  expect(faultView({ reason: "page_changed" }).retry).toBe("now");
  expect(faultView({ reason: "no_selection" }).retry).toBe("no");
});

test("every page that is not attached has words of its own, and says whether talk goes on", () => {
  const kinds = [
    "ai_off",
    "private",
    "sensitive",
    "not_web",
    "no_model",
    "unsupported",
    "loading",
    "unavailable",
  ] as const;
  const titles = kinds.map((kind) => availabilityView(kind).title);
  expect(new Set(titles).size).toBe(titles.length);
  expect(availabilityView("private").talks).toBe(false);
  expect(availabilityView("ai_off").talks).toBe(false);
  expect(availabilityView("sensitive").talks).toBe(true);
  expect(availabilityView("not_web").talks).toBe(true);
});

test("a reply that ran too long may be sent again", () => {
  expect(faultView({ reason: "too_long" }).retry).toBe("now");
});

test("a page still loading is asked again, not called unavailable", () => {
  const view = faultView({ reason: "loading" });
  expect(view.retry).toBe("now");
  expect(view.message).toContain("still loading");
  expect(faultView({ reason: "invalid" }).retry).toBe("no");
});

test("a model timeout names stalled or overlong progress, not provider failure", () => {
  const view = faultView({ reason: "timed_out" });
  expect(view).toMatchObject({ retry: "now", fix: null });
  expect(view.message).toMatch(/stopped responding|too long/u);
  expect(view.message).not.toBe(model("provider_down").message);
});

test("a model call a SOCKS proxy paused says why, not to check the connection", () => {
  const view = faultView({
    reason: "model",
    fault: "unreachable",
    retry_after_ms: null,
    proxy_paused: true,
  });
  expect(view.message).toBe("ro's own requests are paused while a SOCKS proxy is set in Settings.");
  expect(view.message).not.toBe(model("unreachable").message);
  expect(view.fix).toBeNull();
});
