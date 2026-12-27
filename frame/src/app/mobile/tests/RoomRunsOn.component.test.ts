import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import "../mobile.css";
import RoomRunsOn from "../components/RoomRunsOn.svelte";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Which computer runs a room's agent work, in the room sheet: shown only, as
// the Mac said; nothing at all while the Mac names none.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

test.each([
  ["usual", [], "If my-mac is off: Use my usual order"],
  ["none", [], "If my-mac is off: Don't use another computer"],
  ["order", ["my-air", "my-mini"], "If my-mac is off: Try my-air, then my-mini"],
])("the room says where its agent work runs: %s", async (fallback, order, line) => {
  await render(RoomRunsOn, {
    runs: { space: "work", on: "my-mac", kind: "mac", fallback, order },
  });
  await expect.element(page.getByRole("region", { name: "Agent work" })).toBeVisible();
  await expect.element(page.getByText("Runs on: my-mac, Mac")).toBeVisible();
  await expect.element(page.getByText(line)).toBeVisible();
  await expect
    .element(
      page.getByText(
        "An iPhone or iPad cannot start agent work yet. Start it in ro on a computer. Change where it runs in this room's settings on a computer.",
      ),
    )
    .toBeVisible();
  // Shown only: nothing to press.
  await expect.element(page.getByRole("radio")).not.toBeInTheDocument();
  await expect.element(page.getByRole("button")).not.toBeInTheDocument();
});

test.each([
  [[], "Keys: Work keys. No computer has keys for this set."],
  [["my-studio"], "Keys: Work keys. Keys are on my-studio only."],
  [["my-studio", "my-air"], "Keys: Work keys. Keys are on my-studio, my-air."],
])("the room names its key set and where its keys are: %j", async (on, line) => {
  await render(RoomRunsOn, {
    runs: { space: "work", on: "my-mac", fallback: "none", keys: "Work keys", keys_on: on },
  });
  await expect.element(page.getByText(line)).toBeVisible();
});

test.each([
  [
    { keys_state: "ended" },
    "Keys: this room's key set ended. Its agent work waits until you choose other keys.",
  ],
  [{ keys_state: "unnamed" }, "Keys: a key set without a name."],
  [
    { keys_state: "unnamed", keys_on: ["my-air"] },
    "Keys: a key set without a name. Keys are on my-air.",
  ],
  [
    { keys_state: "holder-unnamed", keys: "Work keys" },
    "Keys: Work keys. Keys are on a computer without a name.",
  ],
  [
    { keys_state: "later-word", keys: "Work keys", keys_on: ["my-air"] },
    "Keys: Work keys. Keys are on my-air only.",
  ],
])("the room says how its keys stand in words: %j", async (state, line) => {
  await render(RoomRunsOn, {
    runs: { space: "work", on: "my-mac", fallback: "none", ...state },
  });
  await expect.element(page.getByText(line, { exact: true })).toBeVisible();
});

test("a name the Mac did not give is said as a claim", async () => {
  await render(RoomRunsOn, {
    runs: {
      space: "work",
      on: "my-air",
      kind: "mac",
      fallback: "order",
      order: ["my-mac"],
      keys: "Work keys",
      keys_on: ["my-air"],
      claimed: ["my-air", "Work keys"],
    },
  });
  await expect.element(page.getByText("Runs on: “my-air” (calls itself so), Mac")).toBeVisible();
  await expect
    .element(page.getByText("If “my-air” (calls itself so) is off: Try my-mac"))
    .toBeVisible();
  await expect
    .element(
      page.getByText(
        "Keys: “Work keys” (named on another computer). Keys are on “my-air” (calls itself so) only.",
      ),
    )
    .toBeVisible();
});

test("a room with each computer's own keys names no key set", async () => {
  await render(RoomRunsOn, { runs: { space: "work", on: "my-mac", fallback: "none" } });
  await expect.element(page.getByText(/^Keys:/u)).not.toBeInTheDocument();
});

test("a fallback word this build does not know shows no line for it", async () => {
  await render(RoomRunsOn, {
    runs: { space: "work", on: "my-mac", kind: null, fallback: "nearest" },
  });
  await expect.element(page.getByText("Runs on: my-mac")).toBeVisible();
  await expect.element(page.getByText(/If my-mac is off/u)).not.toBeInTheDocument();
});

test("a room the Mac names no computer for shows nothing about agent work", async () => {
  await page.viewport(390, 844);
  const transport = createMockTransport({ paired: true });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.editSpace(app.currentSpace!.id);
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  await expect.element(sheet).toBeVisible();
  await expect.element(sheet.getByRole("region", { name: copy.agentWork })).not.toBeInTheDocument();
});
