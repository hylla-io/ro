import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import "$styles/global.css";
import "$shared/ui/Menu/surface.css";
import type { RoomProtectionRowView, SpaceView } from "$shared/ipc/bindings";
import { pressShiftTab, pressTab } from "$shared/testing/keyboard";
import StrictRoom from "../components/StrictRoom.svelte";

const native = vi.hoisted(() => ({
  set: vi.fn(async (..._args: unknown[]) => ({ outcome: "applied" as string })),
}));
vi.mock("$domain/tabs", async () => {
  const { room: front } = await import("./strict-room-stub.svelte");
  return {
    tabs: {
      protectionAvailable: () => front.available,
      activeSpace: () => front.space,
      setSpaceProtection: native.set,
    },
  };
});
import { room as front } from "./strict-room-stub.svelte";

function rows(strictOn: boolean, choice: "inherit" | "on" | "off" = "on"): RoomProtectionRowView[] {
  return [
    {
      option: "round_page_size",
      choice: "inherit",
      app_default: false,
      on: false,
      forced_by_strict: false,
    },
    { option: "strict", choice, app_default: false, on: strictOn, forced_by_strict: false },
    {
      option: "tracking_codes",
      choice: "inherit",
      app_default: false,
      on: strictOn,
      forced_by_strict: strictOn,
    },
    {
      option: "cookie_banners",
      choice: "inherit",
      app_default: false,
      on: strictOn,
      forced_by_strict: strictOn,
    },
  ];
}

function room(strictOn: boolean, choice: "inherit" | "on" | "off" = "on"): SpaceView {
  return {
    id: "bank",
    name: "Bank",
    icon: null,
    color: 0,
    theme: null,
    tabs: 1,
    previews: [],
    login: null,
    protection: rows(strictOn, choice),
  } as SpaceView;
}

beforeEach(() => {
  front.available = true;
  front.space = room(true);
  native.set.mockImplementation(async () => ({ outcome: "applied" }));
});
afterEach(() => vi.clearAllMocks());

test("a strict room is named, says what strict does, and offers one way to turn it off", async () => {
  const screen = await render(StrictRoom);
  const group = screen.getByRole("group", { name: "Strict room" });
  await expect.element(group).toBeVisible();
  await expect.element(group.getByText(/Links to other sites send no referrer/u)).toBeVisible();
  const off = group.getByRole("button", { name: "Turn off strict for this room" });
  await expect.element(off).toBeVisible();
  await expect.element(off).toHaveAccessibleDescription(/Links to other sites send no referrer/u);
  const box = off.element().getBoundingClientRect();
  expect(box.height).toBeGreaterThanOrEqual(24);
});

test("strict from the app setting is a strict room too", async () => {
  front.space = room(true, "inherit");
  const screen = await render(StrictRoom);
  await expect.element(screen.getByRole("group", { name: "Strict room" })).toBeVisible();
});

test("an ordinary room, or a platform without room protection, shows nothing", async () => {
  front.space = room(false, "inherit");
  const ordinary = await render(StrictRoom);
  expect(ordinary.container.textContent?.trim()).toBe("");
  ordinary.unmount();
  front.space = room(true);
  front.available = false;
  const none = await render(StrictRoom);
  expect(none.container.textContent?.trim()).toBe("");
});

test("the keyboard reaches the button, and pressing it turns strict off for this room only, with focus on what changed", async () => {
  const screen = await render(StrictRoom);
  const before = document.createElement("button");
  before.textContent = "before";
  document.body.prepend(before);
  before.focus();
  await pressTab();
  const off = screen.getByRole("button", { name: "Turn off strict for this room" });
  await expect.element(off).toHaveFocus();

  native.set.mockImplementation(async () => {
    front.space = room(false, "off");
    return { outcome: "applied" };
  });
  await off.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("bank", "strict", "off");
  // The projection that follows has strict off; the line that says so takes focus.
  const done = screen.getByText("Strict is off for this room. It applies as pages load.");
  await expect.element(done).toHaveFocus();
  await expect
    .element(screen.getByRole("button", { name: "Turn off strict for this room" }))
    .not.toBeInTheDocument();
  await pressShiftTab();
  expect(document.activeElement).toBe(before);
  before.remove();
});

test("a refused change says so and keeps the button", async () => {
  native.set.mockImplementation(async () => ({ outcome: "rejected" }));
  const screen = await render(StrictRoom);
  await screen.getByRole("button", { name: "Turn off strict for this room" }).click();
  await expect
    .element(screen.getByRole("alert"))
    .toHaveTextContent("That did not work. Try again.");
  await expect
    .element(screen.getByRole("button", { name: "Turn off strict for this room" }))
    .toBeVisible();
});
