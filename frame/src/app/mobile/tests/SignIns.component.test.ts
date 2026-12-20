import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Sign-ins per space in WebKit: the Sign-ins picker in the space editor,
// the question before pages reload with other sign-ins, and Settings ›
// Sign-ins, by their names, roles, focus and target size.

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

const focused = () => document.activeElement as HTMLElement | null;

function atLeast44(element: Element) {
  const box = element.getBoundingClientRect();
  expect(box.height, element.textContent ?? "").toBeGreaterThanOrEqual(44);
}

test("the space editor offers one labelled Sign-ins picker, and makes a set by name", async () => {
  const { app, transport } = await chrome();
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  const picker = sheet.getByRole("combobox", { name: copy.signIns });
  await expect.element(picker).toBeVisible();
  await expect.element(picker).toHaveAccessibleDescription(copy.signInsHelp);
  atLeast44(picker.element());
  const options = [...(picker.element() as HTMLSelectElement).options].map((o) => o.text);
  expect(options).toEqual([copy.signInsMain, "Bank", copy.signInsNew]);
  await expect.element(picker).toHaveValue("");

  // "New sign-ins…" asks a name, with the focus in its field.
  await picker.selectOptions(copy.signInsNew);
  const name = sheet.getByRole("textbox", { name: copy.signInsName });
  await expect.element(name).toHaveFocus();
  // Escape goes back to the set picked before, the editor still open.
  await userEvent.keyboard("{Escape}");
  await expect.element(name).not.toBeInTheDocument();
  await expect.element(picker).toHaveFocus();
  await expect.element(picker).toHaveValue("");
  expect(app.sheet).toBe("space");

  await picker.selectOptions(copy.signInsNew);
  await expect.element(name).toHaveFocus();
  await userEvent.keyboard("Travel{Enter}");
  await expect.element(name).not.toBeInTheDocument();
  await expect.element(picker).toHaveFocus();
  const made = transport.library().logins!.find((set) => set.name === "Travel")!;
  expect(made.id).toMatch(/^logins-/u);
  await expect.element(picker).toHaveValue(made.id);
  // Nothing is given to the space until it is saved.
  expect(transport.library().spaces[0]!.login).toBeUndefined();
  expect(app.sheet).toBe("space");
});

test("other sign-ins for a space with open tabs ask first, in an alert dialog", async () => {
  const { app, transport } = await chrome();
  app.editSpace("space-work");
  const sheet = page.getByRole("dialog", { name: copy.editSpaceTitle });
  await sheet.getByRole("combobox", { name: copy.signIns }).selectOptions("Bank");
  await sheet.getByRole("button", { name: copy.save }).click();
  const ask = page.getByRole("alertdialog", { name: copy.loginAskTitle("Work") });
  await expect.element(ask).toBeVisible();
  const tabs = transport.library().spaces[0]!.tabCount;
  await expect.element(ask).toHaveAccessibleDescription(copy.loginAskBody(tabs));
  // Cancel has the focus, so a stray Return changes nothing.
  const cancel = ask.getByRole("button", { name: copy.cancel });
  await expect.element(cancel).toHaveFocus();
  for (const button of ask.element().querySelectorAll("footer button")) atLeast44(button);
  await ask.getByRole("button", { name: copy.change }).click();
  await expect.element(ask).not.toBeInTheDocument();
  expect(app.sheet).toBeNull();
  expect(transport.library().spaces[0]!.login).toBe("logins-bank");
});

test("moving a tab to a space with other sign-ins asks with the owner's words; Escape keeps it", async () => {
  const { app, transport } = await chrome();
  transport.remote((library) => {
    library.spaces[1]!.login = "logins-bank";
  });
  const tab = app.state.tabs[0]!.id;
  app.startMove({ kind: "tab", id: tab });
  await page
    .getByRole("dialog", { name: copy.moveTitle })
    .getByRole("button", { name: "Home" })
    .click();
  const ask = page.getByRole("alertdialog", { name: "Move to Home?" });
  await expect.element(ask).toBeVisible();
  await expect
    .element(ask)
    .toHaveAccessibleDescription(
      "It uses other sign-ins. The page reloads and you may be signed out there.",
    );
  await expect.element(ask.getByRole("button", { name: copy.cancel })).toHaveFocus();
  await expect.element(ask.getByRole("button", { name: copy.move })).toBeVisible();
  await userEvent.keyboard("{Escape}");
  await expect.element(ask).not.toBeInTheDocument();
  expect(app.library.tabSpaces[tab] ?? app.library.currentSpaceId).toBe("space-work");
});

test("Settings › Sign-ins lists each set; Delete is off, with the reason, while a space uses it", async () => {
  const { app, transport } = await chrome();
  app.open("settings");
  const list = page.getByRole("list", { name: copy.signIns });
  await expect.element(list).toBeVisible();
  const remove = list.getByRole("button", { name: copy.deleteNamed("Bank") });
  await expect.element(remove).toBeEnabled();
  await expect.element(remove).toHaveAccessibleDescription(copy.signInsUnused);
  transport.remote((library) => {
    library.spaces[0]!.login = "logins-bank";
  });
  await expect.element(remove).toBeDisabled();
  await expect.element(remove).toHaveAccessibleDescription(copy.signInsUsedBy(["Work"]));
  await expect.element(list.getByText(copy.signInsUsedBy(["Work"]))).toBeVisible();
  for (const button of list.element().querySelectorAll("button")) atLeast44(button);

  // Rename in place; the focus comes back to the row's Rename.
  await list.getByRole("button", { name: copy.renameNamed("Bank") }).click();
  const field = list.getByRole("textbox", { name: copy.newName });
  await expect.element(field).toHaveFocus();
  await userEvent.clear(field);
  await userEvent.keyboard("Money{Enter}");
  const renamed = list.getByRole("button", { name: copy.renameNamed("Money") });
  await expect.element(renamed).toHaveFocus();
  expect(transport.library().logins![0]!.name).toBe("Money");

  // Unused again: Delete asks, then the set is gone.
  transport.remote((library) => {
    delete library.spaces[0]!.login;
  });
  await list.getByRole("button", { name: copy.deleteNamed("Money") }).click();
  const ask = page.getByRole("alertdialog", { name: copy.deleteSignInsTitle });
  await expect
    .element(ask)
    .toHaveAccessibleDescription(`${copy.deleteSignInsBody} ${copy.deleteSignInsSpread("Money")}`);
  await ask.getByRole("button", { name: copy.delete }).click();
  await expect.element(page.getByText(copy.noSignIns)).toBeVisible();
  expect(transport.library().logins).toEqual([]);
  expect(focused()).not.toBeNull();
});

test("a device that never linked offers no sign-ins", async () => {
  const { app } = await chrome(false);
  app.editSpace("local");
  await expect.element(page.getByRole("dialog", { name: copy.editSpaceTitle })).toBeVisible();
  await expect.element(page.getByRole("combobox", { name: copy.signIns })).not.toBeInTheDocument();
  app.open("settings");
  await expect.element(page.getByRole("list", { name: copy.signIns })).not.toBeInTheDocument();
  await expect.element(page.getByText(copy.noSignIns)).not.toBeInTheDocument();
});

test("a space with its own sign-ins says so to VoiceOver in the switcher", async () => {
  const { app, transport } = await chrome();
  transport.remote((library) => {
    library.spaces[0]!.login = "logins-bank";
  });
  app.open("tabs");
  const work = page.getByRole("navigation", { name: copy.spaces }).getByRole("button", {
    name: "Work",
    exact: true,
  });
  await expect.element(work).toHaveAccessibleDescription(copy.signInsOf("Bank"));
  const home = page.getByRole("navigation", { name: copy.spaces }).getByRole("button", {
    name: "Home",
    exact: true,
  });
  await expect.element(home).not.toHaveAttribute("aria-describedby");
});

test("a tab waiting for its sign-ins says why in a live region, and can use Main after a yes", async () => {
  const { app, transport } = await chrome();
  const tab = app.activeTab!.id;
  const first: string[] = [];
  const watch = new MutationObserver((records) => {
    for (const record of records)
      for (const node of record.addedNodes)
        if (node instanceof HTMLElement && node.querySelector?.("[role=status] h2"))
          first.push(node.querySelector("[role=status]")!.textContent?.trim() ?? "");
  });
  watch.observe(document.body, { childList: true, subtree: true });
  transport.remote((library) => {
    library.waitingTabs = [tab];
    library.holdsSignIns = true;
  });
  const region = page.getByRole("status").filter({ hasText: copy.signInsWaitingTitle });
  await expect.element(region).toMatchTextContent(copy.signInsWaiting);
  watch.disconnect();
  // The region came first, empty; its words followed, so they are read out.
  expect(first).toEqual([""]);

  // A way out: Main sign-ins, after the same kind of question.
  const use = page.getByRole("button", { name: copy.useMainSignIns });
  atLeast44(use.element());
  await use.click();
  const space = app.library.spaces.find((each) => each.id === app.library.currentSpaceId)!;
  const ask = page.getByRole("alertdialog", { name: copy.useMainAskTitle(space.name) });
  await expect.element(ask).toBeVisible();
  await expect.element(ask.getByRole("button", { name: copy.cancel })).toHaveFocus();
  expect(transport.library().waitingTabs).toEqual([tab]);
  await ask.getByRole("button", { name: copy.useMain }).click();
  await expect.element(ask).not.toBeInTheDocument();
  expect(transport.library().waitingTabs).toEqual([]);
  await expect.element(region).not.toBeInTheDocument();
});
