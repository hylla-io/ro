import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import "$styles/global.css";
import "$shared/ui/Menu/surface.css";
import type { RoomProtectionRowView, SpaceView, TabView } from "$shared/ipc/bindings";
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
      spaces: () => front.spaces,
      tabs: () => front.tabs,
      // The sidebar's room: never the one the panel reads.
      activeSpace: () => front.spaces.at(-1),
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

function room(strictOn: boolean, choice: "inherit" | "on" | "off" = "on", id = "bank"): SpaceView {
  return {
    id,
    name: id === "bank" ? "Bank" : "Home",
    icon: null,
    color: 0,
    theme: null,
    tabs: 1,
    previews: [],
    login: null,
    protection: rows(strictOn, choice),
  } as SpaceView;
}

function page(id: string, roomId: string | null): TabView {
  return { id, room: roomId } as TabView;
}

/** Sets the bank room (strict by `strictOn`) with its page, `bank-page`. */
function bank(strictOn: boolean, choice: "inherit" | "on" | "off" = "on") {
  front.spaces = [room(strictOn, choice)];
  front.tabs = [page("bank-page", "bank")];
}

const ofBank = { tab: "bank-page" };

beforeEach(() => {
  front.available = true;
  bank(true);
  native.set.mockImplementation(async () => ({ outcome: "applied" }));
});
afterEach(() => vi.clearAllMocks());

test("a strict room is named, says what strict does, and offers one way to turn it off", async () => {
  const screen = await render(StrictRoom, ofBank);
  const group = screen.getByRole("group", { name: "Strict room" });
  await expect.element(group).toBeVisible();
  await expect
    .element(group.getByText(/links to other sites do not say where you came from/u))
    .toBeVisible();
  const off = group.getByRole("button", { name: "Turn off strict for this room" });
  await expect.element(off).toBeVisible();
  await expect
    .element(off)
    .toHaveAccessibleDescription(/links to other sites do not say where you came from/u);
  const box = off.element().getBoundingClientRect();
  expect(box.height).toBeGreaterThanOrEqual(24);
});

test("strict from the app setting is a strict room too", async () => {
  bank(true, "inherit");
  const screen = await render(StrictRoom, ofBank);
  await expect.element(screen.getByRole("group", { name: "Strict room" })).toBeVisible();
});

test("an ordinary room, or a platform without room protection, shows nothing", async () => {
  bank(false, "inherit");
  const ordinary = await render(StrictRoom, ofBank);
  expect(ordinary.container.textContent?.trim()).toBe("");
  ordinary.unmount();
  bank(true);
  front.available = false;
  const none = await render(StrictRoom, ofBank);
  expect(none.container.textContent?.trim()).toBe("");
});

test("the keyboard reaches the button, and pressing it turns strict off for this room only, with focus on what changed", async () => {
  const screen = await render(StrictRoom, ofBank);
  const before = document.createElement("button");
  before.textContent = "before";
  document.body.prepend(before);
  before.focus();
  await pressTab();
  const off = screen.getByRole("button", { name: "Turn off strict for this room" });
  await expect.element(off).toHaveFocus();

  native.set.mockImplementation(async () => {
    front.spaces = [room(false, "off")];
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
  const screen = await render(StrictRoom, ofBank);
  await screen.getByRole("button", { name: "Turn off strict for this room" }).click();
  await expect
    .element(screen.getByRole("alert"))
    .toHaveTextContent("That did not work. Try again.");
  await expect
    .element(screen.getByRole("button", { name: "Turn off strict for this room" }))
    .toBeVisible();
});

test("the panel reads the page's own room, not the sidebar's", async () => {
  // The sidebar shows Home (ordinary); the page shown is Bank's (strict).
  front.spaces = [room(true, "on", "bank"), room(false, "inherit", "home")];
  front.tabs = [page("bank-page", "bank"), page("home-page", "home")];
  const strict = await render(StrictRoom, ofBank);
  await strict.getByRole("button", { name: "Turn off strict for this room" }).click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("bank", "strict", "off");
  strict.unmount();
  // A page of the ordinary room shows nothing, though another room is strict.
  front.spaces = [room(false, "inherit", "home"), room(true, "on", "bank")];
  const ordinary = await render(StrictRoom, { tab: "home-page" });
  expect(ordinary.container.textContent?.trim()).toBe("");
  ordinary.unmount();
  // A page in no room (a mini window's), or one not shown here, has none.
  front.tabs = [page("mini-page", null)];
  const none = await render(StrictRoom, { tab: "mini-page" });
  expect(none.container.textContent?.trim()).toBe("");
  none.unmount();
  const unknown = await render(StrictRoom, { tab: null });
  expect(unknown.container.textContent?.trim()).toBe("");
});

test("where the room cannot be changed (a private window), it says so without the button", async () => {
  const screen = await render(StrictRoom, { ...ofBank, changeable: false });
  const group = screen.getByRole("group", { name: "Strict room" });
  await expect.element(group).toBeVisible();
  await expect
    .element(group.getByText(/links to other sites do not say where you came from/u))
    .toBeVisible();
  await expect
    .element(screen.getByRole("button", { name: "Turn off strict for this room" }))
    .not.toBeInTheDocument();
  // Nothing in it takes the keyboard.
  const before = document.createElement("button");
  before.textContent = "before";
  const after = document.createElement("button");
  after.textContent = "after";
  document.body.prepend(before);
  document.body.append(after);
  before.focus();
  await pressTab();
  expect(document.activeElement).toBe(after);
  before.remove();
  after.remove();
});
