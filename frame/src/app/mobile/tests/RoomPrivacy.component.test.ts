import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Privacy per room in WebKit: the room sheet's labelled pickers, the rows
// strict turns on, what this device keeps after the Mac stops sending it,
// and the app settings in Settings, by their names, roles, focus and size.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function chrome(paired = true) {
  await page.viewport(390, 844);
  const transport = createMockTransport({ paired });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await app.setNavigation(true);
  await render(MobileApp, { app, transport });
  return { app, transport };
}

const NAMES = [
  copy.protectionOption.round_page_size,
  copy.protectionOption.strict,
  copy.protectionOption.tracking_codes,
  copy.protectionOption.cookie_banners,
];

function atLeast44(element: Element) {
  const box = element.getBoundingClientRect();
  expect(box.height, element.textContent ?? "").toBeGreaterThanOrEqual(44);
}

const texts = (select: Element) =>
  [...(select as HTMLSelectElement).options].map((option) => option.text.trim());

test("a room offers one labelled picker per option, the first naming the app setting", async () => {
  const { app } = await chrome();
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  await expect.element(sheet.getByRole("heading", { name: copy.privacy })).toBeVisible();
  for (const name of NAMES) {
    const picker = sheet.getByRole("combobox", { name });
    await expect.element(picker).toBeEnabled();
    await expect.element(picker).toHaveAccessibleDescription(copy.roomPrivacyHelp);
    await expect.element(picker).toHaveValue("inherit");
    atLeast44(picker.element());
    expect(texts(picker.element())).toEqual([
      copy.protectionAppSetting(false),
      copy.protectionOn,
      copy.protectionOff,
    ]);
  }

  // The keyboard walks the pickers in order.
  const first = sheet.getByRole("combobox", { name: NAMES[0] });
  first.element().focus();
  for (const name of NAMES.slice(1)) {
    await pressTab();
    await expect.element(sheet.getByRole("combobox", { name })).toHaveFocus();
  }
});

test("strict turns two rows on and says so; saving sends only the room's choice", async () => {
  const { app, transport } = await chrome();
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  const status = sheet.getByRole("status").filter({ hasText: copy.protectionStrictCovers });
  await sheet.getByRole("combobox", { name: copy.protectionOption.strict }).selectOptions("on");
  await expect.element(status).toBeInTheDocument();
  for (const name of [copy.protectionOption.tracking_codes, copy.protectionOption.cookie_banners]) {
    const row = sheet.getByRole("combobox", { name });
    await expect.element(row).toBeDisabled();
    await expect.element(row).toHaveAccessibleDescription(copy.protectionStrictReason);
    expect(texts(row.element())).toEqual([copy.protectionStrictOn]);
  }
  // The page size is not strict's: it keeps its own picker.
  await expect
    .element(sheet.getByRole("combobox", { name: copy.protectionOption.round_page_size }))
    .toBeEnabled();
  // Nothing is sent until the room is saved.
  expect(transport.library().spaces[0]!.protection).toBeUndefined();

  await sheet.getByRole("button", { name: copy.save }).click();
  await expect.element(sheet).not.toBeInTheDocument();
  // No question: nothing reloads.
  await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
  expect(transport.library().spaces[0]!.protection).toEqual({ strict: "on" });
  expect(transport.library().spaces[0]!.effective?.referrer_cut).toBe(true);
  const sent = transport.calls
    .filter((call) => call.command === "library")
    .map((call) => (call.args as { command: { kind: string } }).command.kind);
  expect(sent.filter((kind) => kind === "setSpaceProtection")).toHaveLength(1);

  // Turning strict off again gives the rows back.
  app.editSpace("space-work");
  const again = page.getByRole("dialog", { name: copy.editSpaceTitle });
  await again.getByRole("combobox", { name: copy.protectionOption.strict }).selectOptions("off");
  await expect
    .element(again.getByRole("combobox", { name: copy.protectionOption.tracking_codes }))
    .toBeEnabled();
});

test("a device that never linked shows no privacy rows", async () => {
  const { app } = await chrome(false);
  app.editSpace("local");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  await expect.element(sheet.getByRole("textbox", { name: copy.spaceName })).toBeVisible();
  await expect.element(sheet.getByRole("heading", { name: copy.privacy })).not.toBeInTheDocument();
  expect(sheet.element().querySelectorAll("select")).toHaveLength(0);
});

test("what this device keeps after the Mac stops sending it goes only after a yes", async () => {
  const { app, transport } = await chrome();
  transport.remote((library) => {
    delete library.protectionOptions;
    library.spaces[0]!.protection = { strict: "on" };
    library.spaces[0]!.held = ["strict"];
  });
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  const kept = copy.protectionHeld([copy.protectionKept(copy.protectionOption.strict, true)]);
  await expect.element(sheet.getByText(kept)).toBeVisible();
  expect(sheet.element().querySelectorAll("select")).toHaveLength(1);
  const release = sheet.getByRole("button", { name: copy.useAppProtection });
  await expect.element(release).toHaveAccessibleDescription(kept);
  atLeast44(release.element());
  await release.click();
  const ask = page.getByRole("alertdialog", { name: copy.useAppProtectionAskTitle("Work") });
  await expect.element(ask).toHaveAccessibleDescription(copy.useAppProtectionAskBody);
  const cancel = ask.getByRole("button", { name: copy.cancel });
  await expect.element(cancel).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  await expect.element(ask).not.toBeInTheDocument();
  expect(transport.library().spaces[0]!.held).toEqual(["strict"]);

  await release.click();
  await page
    .getByRole("alertdialog", { name: copy.useAppProtectionAskTitle("Work") })
    .getByRole("button", { name: copy.useAppProtectionConfirm })
    .click();
  await expect.element(sheet.getByText(kept)).not.toBeInTheDocument();
  expect(transport.library().spaces[0]!.held).toBeUndefined();
  expect(transport.library().spaces[0]!.protection).toBeUndefined();
});

test("Settings holds the app settings; a room that uses them names the new one", async () => {
  const { app } = await chrome();
  app.open("settings");
  const settings = page.getByRole("dialog", { name: copy.settings });
  for (const name of [copy.roundPageSize, copy.strictRooms, copy.blockCookieBanners]) {
    await expect.element(settings.getByRole("switch", { name })).not.toBeChecked();
  }
  const strict = settings.getByRole("switch", { name: copy.strictRooms });
  await expect.element(strict).toHaveAccessibleDescription(copy.strictRoomsHelp);
  await strict.click();
  await expect.poll(() => app.state.settings.strictRooms).toBe(true);
  expect(app.state.settings.roundPageSize).toBe(false);
  app.close();

  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  const picker = sheet.getByRole("combobox", { name: copy.protectionOption.strict });
  await expect.element(picker).toBeVisible();
  expect(texts(picker.element())[0]).toBe(copy.protectionAppSetting(true));
  // The app's strict covers the same rows in a room that uses it.
  await expect
    .element(sheet.getByRole("combobox", { name: copy.protectionOption.cookie_banners }))
    .toBeDisabled();
});

test("forget when ro closes asks first, names the rooms it shares, and is sent on save", async () => {
  const { app, transport } = await chrome();
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  const forget = sheet.getByRole("switch", { name: copy.protectionOption.forget_on_quit });
  await expect.element(forget).not.toBeChecked();
  await expect.element(forget).toHaveAccessibleDescription(copy.forgetHelp);
  // Its row, label and switch together, is a full-size target.
  atLeast44(forget.element().closest(".toggle")!);
  // Not a picker: there is no app setting to name.
  expect(
    sheet.getByRole("combobox", { name: copy.protectionOption.forget_on_quit }).query(),
  ).toBeNull();

  await forget.click();
  const ask = sheet.getByRole("alertdialog", { name: copy.forgetAskTitle });
  await expect.element(ask.getByText(copy.forgetAskBody)).toBeVisible();
  // Home uses the same sign-ins (the device's own), so it forgets too.
  await expect.element(ask.getByText(copy.forgetAskShared(["Home"]))).toBeVisible();
  await expect.element(ask.getByText(copy.forgetAskTabs)).toBeVisible();
  const cancel = ask.getByRole("button", { name: copy.cancel });
  await expect.element(cancel).toHaveFocus();
  atLeast44(cancel.element());
  atLeast44(ask.getByRole("button", { name: copy.forgetAskConfirm }).element());
  // Escape answers the question, not the sheet.
  await userEvent.keyboard("{Escape}");
  await expect.element(ask).not.toBeInTheDocument();
  await expect.element(sheet).toBeVisible();
  await expect.element(forget).toHaveFocus();
  await expect.element(forget).not.toBeChecked();

  await forget.click();
  await sheet.getByRole("button", { name: copy.forgetAskConfirm }).click();
  await expect.element(forget).toBeChecked();
  await expect
    .element(sheet.getByRole("status").filter({ hasText: copy.forgetChosen }))
    .toBeInTheDocument();
  // Nothing is sent until the room is saved.
  expect(transport.library().spaces[0]!.protection).toBeUndefined();
  await sheet.getByRole("button", { name: copy.save }).click();
  await expect.element(sheet).not.toBeInTheDocument();
  expect(transport.library().spaces[0]!.protection).toEqual({ forget_on_quit: "on" });

  // Off again needs no question.
  app.editSpace("space-work");
  const again = page.getByRole("dialog", { name: copy.editSpaceTitle });
  await again.getByRole("switch", { name: copy.protectionOption.forget_on_quit }).click();
  expect(page.getByRole("alertdialog").query()).toBeNull();
  await again.getByRole("button", { name: copy.save }).click();
  await expect.element(again).not.toBeInTheDocument();
  expect(transport.library().spaces[0]!.protection).toBeUndefined();
});

test("a room whose sign-ins another forgetting room shares says so", async () => {
  const { app, transport } = await chrome();
  transport.remote((library) => {
    library.spaces[1]!.protection = { forget_on_quit: "on" };
  });
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  const forget = sheet.getByRole("switch", { name: copy.protectionOption.forget_on_quit });
  await expect.element(forget).not.toBeChecked();
  await expect.element(forget).toHaveAccessibleDescription(copy.forgetShared);
});
