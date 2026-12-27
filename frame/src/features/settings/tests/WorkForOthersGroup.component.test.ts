import "$styles/global.css";
import { beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { AskerHere, TakesWork, WorkForOthers } from "$shared/ipc/bindings";
import { gave } from "$shared/lib/tests/names";
import WorkForOthersGroup from "../components/sync/WorkForOthersGroup.svelte";

const native = vi.hoisted(() => ({ agentRunsForOthers: vi.fn<() => Promise<WorkForOthers>>() }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings(native);
});
beforeEach(() => native.agentRunsForOthers.mockReset());

const air = (more: Partial<AskerHere> = {}): AskerHere => ({
  id: "air",
  name: gave("my-air"),
  belongs: true,
  allowed: true,
  spent: 120_000,
  set_aside: 0,
  limit: 3_000_000,
  starts: 2,
  max_starts: 20,
  runs: [],
  ...more,
});
const work = (computers: AskerHere[], state: TakesWork = "taking"): WorkForOthers => ({
  shows: true,
  known: true,
  state,
  computers,
});

test("a computer that does no work for others shows nothing", async () => {
  native.agentRunsForOthers.mockResolvedValue({
    shows: false,
    known: false,
    state: "taking",
    computers: [],
  });
  const screen = await render(WorkForOthersGroup);
  await expect.poll(() => native.agentRunsForOthers.mock.calls.length).toBe(1);
  expect(screen.container.textContent?.trim()).toBe("");
});

test("what was spent and what is set aside are said apart, and how to stop it", async () => {
  const asked_at = Date.UTC(2026, 11, 20, 9, 30);
  native.agentRunsForOthers.mockResolvedValue(
    work([
      air({
        set_aside: 500_000,
        runs: [
          { asked_at, state: "running", cost: { kind: "set_aside", micro_usd: 500_000 } },
          { asked_at, state: "done", cost: { kind: "counted", micro_usd: 120_000 } },
          { asked_at, state: "stopped", cost: { kind: "all", micro_usd: 500_000 } },
          { asked_at, state: "refused", cost: { kind: "counted", micro_usd: 0 } },
        ],
      }),
    ]),
  );
  await render(WorkForOthersGroup);
  await expect
    .element(page.getByText("Last 24 hours: $0.12 of $3.00. Requests: 2 of 20."))
    .toBeVisible();
  await expect.element(page.getByText("$0.50 more is set aside for what runs now.")).toBeVisible();
  const rows = page.getByRole("listitem");
  expect(rows.nth(0).element().textContent).toContain("working Up to $0.50 is set aside.");
  expect(rows.nth(1).element().textContent).toContain("Done Cost: $0.12.");
  expect(rows.nth(2).element().textContent).toContain("Counted as $0.50, all that was set aside.");
  expect(rows.nth(3).element().textContent).toContain("Not started");
  await expect
    .element(page.getByText("turn off “Can start agent work here” for my-air above"))
    .toBeVisible();
  // The one voice of the group: who is worked for now.
  await expect
    .element(page.getByRole("status").first())
    .toHaveTextContent("Working for my-air now.");
});

test("each thing that keeps it from taking work has its own words", async () => {
  const states: TakesWork[] = [
    "no_ai",
    "no_work",
    "no_sync",
    "no_model",
    "proxy",
    "not_this_mac",
    "not_ready",
    "not_open",
  ];
  const seen = new Set<string>();
  for (const state of states) {
    native.agentRunsForOthers.mockResolvedValue(work([air()], state));
    const screen = await render(WorkForOthersGroup);
    const line = page.getByText("Takes no work now:");
    await expect.element(line).toBeVisible();
    seen.add(line.element().textContent!);
    await screen.unmount();
  }
  expect(seen.size).toBe(states.length);
});

test("what could not be read is called neither nothing nor free", async () => {
  for (const state of ["not_open", "taking"] as const) {
    const unread = air({ spent: 0, starts: 0 });
    native.agentRunsForOthers.mockResolvedValue({ ...work([unread], state), known: false });
    const screen = await render(WorkForOthersGroup);
    await expect
      .element(page.getByText("ro cannot tell now what ran here or what it cost."))
      .toBeVisible();
    expect(screen.container.textContent).not.toContain("$");
    expect(screen.container.textContent).not.toContain("Nothing has run here");
    // The way to stop it is still there.
    await expect.element(page.getByText("To stop this")).toBeVisible();
    await screen.unmount();
  }
});

test("no run is listed under words that say ro cannot tell what ran", async () => {
  const asked_at = Date.UTC(2026, 11, 20, 9, 30);
  const run = { asked_at, state: "done", cost: { kind: "counted", micro_usd: 120_000 } } as const;
  // The runs of one were read, and the limit of the other was not.
  const computers = [air({ runs: [run] }), air({ id: "mini", name: gave("my-mini"), limit: 0 })];
  native.agentRunsForOthers.mockResolvedValue({ ...work(computers), known: false });
  const screen = await render(WorkForOthersGroup);
  await expect
    .element(page.getByText("ro cannot tell now what ran here or what it cost."))
    .toBeVisible();
  await expect.element(page.getByRole("listitem")).not.toBeInTheDocument();
  expect(screen.container.textContent).not.toContain("$");
});

test("a computer that left is still accounted for, with no switch to look for", async () => {
  native.agentRunsForOthers.mockResolvedValue(
    work([air({ id: "gone", name: null, belongs: false, allowed: false })]),
  );
  await render(WorkForOthersGroup);
  await expect
    .element(page.getByRole("heading", { name: "A computer that left your group" }))
    .toBeVisible();
  await expect.element(page.getByText("To stop this")).not.toBeInTheDocument();
});

test("a change above is read at once", async () => {
  native.agentRunsForOthers.mockResolvedValue(work([air()]));
  const screen = await render(WorkForOthersGroup, { changes: 0 });
  await expect.element(page.getByText("To stop this")).toBeVisible();
  native.agentRunsForOthers.mockResolvedValue(work([air({ allowed: false })]));
  await screen.rerender({ changes: 1 });
  await expect.element(page.getByText("To stop this")).not.toBeInTheDocument();
});
