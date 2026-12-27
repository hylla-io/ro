import "$styles/global.css";
import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { AskerHere, WorkForOthers } from "$shared/ipc/bindings";
import { gave } from "$shared/lib/tests/names";
import WorkForOthersGroup from "../components/sync/WorkForOthersGroup.svelte";

const native = vi.hoisted(() => ({ agentRunsForOthers: vi.fn<() => Promise<WorkForOthers>>() }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings(native);
});

const at = Date.UTC(2026, 11, 20, 9, 30);
const quiet: AskerHere = {
  id: "air",
  name: gave("my-air"),
  belongs: true,
  allowed: true,
  spent: 0,
  set_aside: 0,
  limit: 3_000_000,
  starts: 0,
  max_starts: 20,
  runs: [],
};
const used: AskerHere = {
  ...quiet,
  spent: 162_000,
  starts: 4,
  runs: [
    { asked_at: at, state: "done", cost: { kind: "counted", micro_usd: 42_000 } },
    { asked_at: at - 3_600_000, state: "stopped", cost: { kind: "counted", micro_usd: 120_000 } },
    { asked_at: at - 7_200_000, state: "refused", cost: { kind: "counted", micro_usd: 0 } },
    { asked_at: at - 9_000_000, state: "failed", cost: { kind: "counted", micro_usd: 900 } },
  ],
};
const looks: [string, WorkForOthers][] = [
  ["others-none", { shows: true, known: true, state: "taking", computers: [quiet] }],
  ["others-used", { shows: true, known: true, state: "taking", computers: [used] }],
  [
    "others-running",
    {
      shows: true,
      known: true,
      state: "taking",
      computers: [
        {
          ...used,
          set_aside: 500_000,
          runs: [
            {
              asked_at: at + 600_000,
              state: "running",
              cost: { kind: "set_aside", micro_usd: 500_000 },
            },
            ...used.runs,
          ],
        },
      ],
    },
  ],
  ["others-off", { shows: true, known: true, state: "no_model", computers: [used] }],
  ["others-not-known", { shows: true, known: false, state: "not_open", computers: [quiet] }],
];

test("what the first computer does for the others, in each state", async () => {
  await page.viewport(760, 640);
  for (const [name, work] of looks) {
    native.agentRunsForOthers.mockResolvedValue(work);
    const screen = await render(WorkForOthersGroup);
    screen.container.style.cssText = "padding: 24px; background: var(--color-bg, Canvas)";
    await expect
      .element(page.getByRole("heading", { name: "Work for your other computers" }))
      .toBeVisible();
    for (const theme of ["light", "dark"]) {
      document.documentElement.dataset.theme = theme;
      await new Promise((done) => setTimeout(done, 250));
      await page
        .elementLocator(screen.container)
        .screenshot({ path: `../../../../../target/look/runs/${name}-${theme}.png` });
    }
    await screen.unmount();
  }
});
