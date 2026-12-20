import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";
import AppletMark from "../components/AppletMark.svelte";
import * as pageIcons from "../icons.svelte";

// Spaces in the chrome, in WebKit: the iPad sidebar and the iPhone tab grid
// with the space switcher, Essentials, other devices' tabs, the delete
// warning, and Settings › Sync, by touch, keyboard and their names.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  pageIcons.clear();
});

/** A site's 32x32 icon, one colour, as native sends it. */
function raster(red: number, green: number, blue: number): string {
  let binary = "";
  for (let at = 0; at < 32 * 32; at += 1) binary += String.fromCharCode(red, green, blue, 255);
  return btoa(binary);
}

async function chrome(options: { wide: boolean; paired: boolean }) {
  await page.viewport(options.wide ? 1180 : 390, options.wide ? 820 : 844);
  const transport = createMockTransport({ paired: options.paired });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await app.setNavigation(true);
  const screen = await render(MobileApp, { app, transport });
  return { app, transport, screen };
}

const focused = () => document.activeElement as HTMLElement | null;
/** Opens the Devices sheet by its one button: the sidebar's on an iPad, the bar's on a phone. */
async function openDevices(wide: boolean) {
  const scope = wide ? page.getByRole("complementary", { name: copy.sidebar }) : page;
  await scope.getByRole("button", { name: copy.devices, exact: true }).click();
  const sheet = page.getByRole("dialog", { name: copy.devices });
  await expect.element(sheet).toBeVisible();
  return sheet;
}

test("the iPad sidebar: spaces, Essentials, kept pages, this iPad's tabs, and one Devices button", async () => {
  const { app } = await chrome({ wide: true, paired: true });
  const sidebar = page.getByRole("complementary", { name: copy.sidebar });
  await expect.element(sidebar.getByRole("navigation", { name: copy.spaces })).toBeVisible();
  const work = sidebar.getByRole("button", { name: "Work", exact: true });
  await expect.element(work).toHaveAttribute("aria-current", "true");
  await expect.element(sidebar.getByRole("button", { name: "Proton Mail" })).toBeVisible();
  await expect.element(sidebar.getByRole("heading", { name: copy.kept })).toBeVisible();
  // The devices are no longer listed under the tabs.
  await expect
    .element(sidebar.getByRole("heading", { name: copy.devices }))
    .not.toBeInTheDocument();
  await expect
    .element(sidebar.getByRole("button", { name: /^MacBook Pro/ }))
    .not.toBeInTheDocument();
  // "On your Mac" is gone; the foot is Private, History, Devices, Settings.
  await expect
    .element(sidebar.getByRole("button", { name: "On your Mac" }))
    .not.toBeInTheDocument();
  const devices = sidebar.getByRole("button", { name: copy.devices, exact: true });
  await expect.element(devices).toHaveAttribute("aria-haspopup", "dialog");
  await expect.element(devices).toHaveAttribute("aria-expanded", "false");
  // Every new control is a 44-point target.
  for (const button of document.querySelectorAll<HTMLElement>(
    ".sidebar .switcher button, .sidebar .items button, .sidebar .foot button",
  )) {
    const box = button.getBoundingClientRect();
    expect(box.height, button.getAttribute("aria-label") ?? "").toBeGreaterThanOrEqual(44);
    expect(box.width, button.getAttribute("aria-label") ?? "").toBeGreaterThanOrEqual(44);
  }
  // Another space: its own tabs; the start page shows the space's Essentials.
  await sidebar.getByRole("button", { name: "Home", exact: true }).click();
  await expect
    .element(sidebar.getByRole("button", { name: "Home", exact: true }))
    .toHaveAttribute("aria-current", "true");
  expect(app.activeTab).toBeNull();
  await expect
    .element(page.getByRole("main").getByRole("button", { name: "The New York Times" }))
    .toBeVisible();
});

for (const wide of [false, true]) {
  test(`the Devices sheet on ${wide ? "an iPad" : "a phone"}: every tab of every device, by space, the space shown first`, async () => {
    const { app, transport } = await chrome({ wide, paired: true });
    const sheet = await openDevices(wide);
    expect(app.sheet).toBe("devices");
    // Opening it asks native for the devices now, and every 15 seconds while it shows.
    expect(
      transport.calls.filter((call) => call.command === "sync_devices_watch").at(-1)?.args,
    ).toEqual({
      watching: true,
    });
    // The Mac first; under it Work (the space shown), then Home.
    const mac = sheet.getByRole("button", { name: /^MacBook Pro/ });
    await expect.element(mac).toHaveAttribute("aria-expanded", "true");
    const macGroups = [...mac.element().closest("li")!.querySelectorAll<HTMLElement>("h4")].map(
      (heading) => heading.textContent?.trim(),
    );
    expect(macGroups).toEqual(["Work", "Home"]);
    await expect
      .element(sheet.getByRole("list", { name: copy.spaceOnDevice("Work", "MacBook Pro") }))
      .toBeVisible();
    await expect
      .element(
        sheet.getByRole("button", { name: copy.openOnDevice("tauri - Rust", "MacBook Pro") }),
      )
      .toBeVisible();
    // A tab in a space not shown is listed too, under its space's name.
    await expect
      .element(
        sheet
          .getByRole("list", { name: copy.spaceOnDevice("Home", "MacBook Pro") })
          .getByRole("button", { name: copy.openOnDevice("BBC Food", "MacBook Pro") }),
      )
      .toBeVisible();
    await expect
      .element(sheet.getByRole("button", { name: copy.openOnDevice("Kite - Wikipedia", "iPad") }))
      .toBeVisible();
    // The devices and their spaces are headings, in order under the sheet's own.
    await expect.element(sheet.getByRole("heading", { level: 3, name: /^iPad/ })).toBeVisible();
    await expect
      .element(sheet.getByRole("heading", { level: 4, name: "Home" }).first())
      .toBeVisible();
    for (const button of sheet.element().querySelectorAll<HTMLElement>(".devices button")) {
      const box = button.getBoundingClientRect();
      expect(box.height, button.getAttribute("aria-label") ?? "").toBeGreaterThanOrEqual(44);
    }
    // Closing it tells native the view went.
    await sheet.getByRole("button", { name: copy.done }).click();
    await expect.poll(() => app.sheet).toBeNull();
    await expect
      .poll(
        () => transport.calls.filter((call) => call.command === "sync_devices_watch").at(-1)?.args,
      )
      .toEqual({ watching: false });
  });
}

test("a device folds away, and its tab opens here in the space shown", async () => {
  const { app, transport } = await chrome({ wide: true, paired: true });
  const sheet = await openDevices(true);
  const mac = sheet.getByRole("button", { name: /^MacBook Pro/ });
  await mac.click();
  await expect.element(mac).toHaveAttribute("aria-expanded", "false");
  await expect
    .element(sheet.getByRole("button", { name: copy.openOnDevice("tauri - Rust", "MacBook Pro") }))
    .not.toBeInTheDocument();
  await mac.click();
  await sheet.getByRole("button", { name: copy.openOnDevice("BBC Food", "MacBook Pro") }).click();
  // The sheet closes too, so its watch ending is the last call; the open came before it.
  await expect
    .poll(() =>
      transport.calls
        .filter((call) => call.command === "library")
        .map((call) => (call.args as { command: { kind: string } }).command.kind)
        .at(-1),
    )
    .toBe("openRemoteTab");
  expect(app.activeTab?.url).toBe("https://www.bbc.co.uk/food");
  expect(app.sheet).toBeNull();
});

test("each space of a device lists five tabs, then Show all", async () => {
  const { transport } = await chrome({ wide: true, paired: true });
  transport.remote((library) => {
    const mac = library.devices.find((device) => device.name === "MacBook Pro")!;
    for (let n = 0; n < 6; n += 1)
      mac.tabs.push({
        url: `https://more.example/${n}`,
        title: `More ${n}`,
        spaceId: "space-work",
        active: false,
      });
  });
  const sheet = await openDevices(true);
  const list = sheet.getByRole("list", { name: copy.spaceOnDevice("Work", "MacBook Pro") });
  const tabRows = () => list.getByRole("button", { name: /, open on MacBook Pro$/ }).elements();
  await expect.poll(() => tabRows().length).toBe(5);
  // Home has one tab: no Show all of its own.
  await expect
    .element(sheet.getByRole("button", { name: copy.showAllIn(1, "Home", "MacBook Pro") }))
    .not.toBeInTheDocument();
  const more = sheet.getByRole("button", { name: copy.showAllIn(8, "Work", "MacBook Pro") });
  await expect.element(more).toHaveAttribute("aria-expanded", "false");
  await expect.element(more).toHaveTextContent(copy.showAll(8));
  (more.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => tabRows().length).toBe(8);
  const fewer = sheet.getByRole("button", { name: copy.showFewerIn("Work", "MacBook Pro") });
  await expect.element(fewer).toHaveAttribute("aria-expanded", "true");
  expect(fewer.element().getBoundingClientRect().height).toBeGreaterThanOrEqual(44);
  await fewer.click();
  await expect.poll(() => tabRows().length).toBe(5);
});

test("a device not heard from for over ten minutes says when it last synced", async () => {
  const { transport } = await chrome({ wide: false, paired: true });
  transport.remote((library) => {
    library.devices.find((device) => device.name === "iPad")!.lastSeen =
      Math.floor(Date.now() / 1000) - 3_600;
  });
  const sheet = await openDevices(false);
  const ipad = sheet.getByRole("button", { name: /^iPad/ });
  await expect.element(ipad).toHaveTextContent(copy.lastSynced(copy.hoursAgo(1)));
  expect(ipad.element().closest("li")?.dataset.stale).toBe("true");
  const mac = sheet.getByRole("button", { name: /^MacBook Pro/ });
  await expect.element(mac).toHaveTextContent(copy.seen(copy.justNow));
  expect(mac.element().closest("li")?.dataset.stale).toBe("false");
});

test("unlinked, there is no Devices button; the tab grid says how to link", async () => {
  const { app } = await chrome({ wide: false, paired: false });
  await expect
    .element(page.getByRole("button", { name: copy.devices, exact: true }))
    .not.toBeInTheDocument();
  app.open("tabs");
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("radio", { name: copy.devices }).click();
  await expect.element(dialog.getByText(copy.linkFirst)).toBeVisible();
  await dialog.getByRole("button", { name: copy.linkInSettings }).click();
  await expect.poll(() => app.sheet).toBe("settings");
});

test("the arrow keys walk the spaces; Return switches", async () => {
  const { app } = await chrome({ wide: true, paired: true });
  const strip = [
    ...document.querySelectorAll<HTMLElement>(
      `.sidebar nav[aria-label="${copy.spaces}"] .strip button`,
    ),
  ];
  expect(strip.map((button) => button.getAttribute("aria-label"))).toEqual([
    "Work",
    "Home",
    copy.newSpace,
  ]);
  strip[0]!.focus();
  await userEvent.keyboard("{ArrowRight}");
  expect(focused()).toBe(strip[1]);
  await userEvent.keyboard("{End}");
  expect(focused()).toBe(strip[2]);
  await userEvent.keyboard("{ArrowLeft}{Enter}");
  await expect.poll(() => app.currentSpace?.name).toBe("Home");
});

test("an Essential's actions; Remove warns that it goes from every linked device", async () => {
  const { app } = await chrome({ wide: true, paired: true });
  const tile = document.querySelector<HTMLElement>(".sidebar .items[data-layout='tiles'] button")!;
  tile.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  const menu = page.getByRole("menu");
  await expect.element(menu).toBeVisible();
  expect(
    [...document.querySelectorAll<HTMLElement>("[role='menuitem']")].map((item) =>
      item.textContent?.trim(),
    ),
  ).toEqual([copy.open, copy.moveToSpace, copy.remove]);
  await page.getByRole("menuitem", { name: copy.remove }).click();
  const dialog = page.getByRole("alertdialog");
  await expect.element(dialog).toBeVisible();
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      `${copy.spreadsTo(["MacBook Pro", "iPad"])} ${copy.restoreHint(30)}`,
    );
  // The focus starts on Cancel, the safe answer.
  expect(focused()?.textContent?.trim()).toBe(copy.cancel);
  await page.getByRole("button", { name: copy.remove, exact: true }).click();
  await expect.element(dialog).not.toBeInTheDocument();
  expect(app.currentSpace?.essentials.map((item) => item.title)).not.toContain("Proton Mail");
});

test("the iPhone tab grid: the space switcher, This iPhone or Devices, and History", async () => {
  const { app } = await chrome({ wide: false, paired: true });
  app.open("tabs");
  const dialog = page.getByRole("dialog");
  await expect.element(dialog.getByRole("navigation", { name: copy.spaces })).toBeVisible();
  const here = dialog.getByRole("radio", { name: copy.thisDevice(null) });
  await expect.element(here).toBeChecked();
  await expect.element(dialog.getByRole("button", { name: "Proton Mail" })).toBeVisible();
  await dialog.getByRole("radio", { name: copy.devices }).click();
  await expect.element(dialog.getByRole("button", { name: /^MacBook Pro/ })).toBeVisible();
  await dialog.getByRole("button", { name: copy.history }).click();
  await expect.poll(() => app.sheet).toBe("history");
});

for (const wide of [false, true]) {
  test(`the switcher's Applets section on ${wide ? "an iPad" : "a phone"}: a heading, named 44-point buttons after the spaces, arrow keys, opened inside the bars`, async () => {
    const { app, transport } = await chrome({ wide, paired: true });
    await transport.invoke("applet_pair", {
      link: "ro-applet://pair?name=notes&base=https%3A%2F%2Fm.ts.net&secret=s",
    });
    if (!wide) app.open("tabs");
    const scope = wide
      ? page.getByRole("complementary", { name: copy.sidebar })
      : page.getByRole("dialog");
    const group = scope.getByRole("navigation", { name: copy.applets });
    await expect.element(group).toBeVisible();
    // A visible heading names the section, not a stray letter.
    await expect.element(scope.getByRole("heading", { name: copy.applets })).toBeVisible();
    // After the spaces, in reading order.
    const navs = [...scope.element().querySelectorAll<HTMLElement>(".switcher nav")];
    const nameOf = (nav: HTMLElement) =>
      nav.getAttribute("aria-label") ??
      document.getElementById(nav.getAttribute("aria-labelledby") ?? "")?.textContent;
    expect(navs.map(nameOf)).toEqual([copy.spaces, copy.applets]);
    const lara = group.getByRole("button", { name: copy.appletOpen("lara"), exact: true });
    const notes = group.getByRole("button", { name: copy.appletOpen("notes"), exact: true });
    for (const button of [lara, notes]) {
      const box = button.element().getBoundingClientRect();
      expect(box.width).toBeGreaterThanOrEqual(44);
      expect(box.height).toBeGreaterThanOrEqual(44);
    }
    // The same roving as the spaces, inside the group.
    (lara.element() as HTMLElement).focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(focused()?.getAttribute("aria-label")).toBe(copy.appletOpen("notes"));
    await userEvent.keyboard("{Home}");
    expect(focused()?.getAttribute("aria-label")).toBe(copy.appletOpen("lara"));
    // Opening one, in the standard layout (the default): like a page, inside
    // the bars; no sheet, its tab in no space.
    const tabs = app.spaceTabs.length;
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => app.frontApplet).toBe("lara");
    expect(app.sheet).toBeNull();
    expect(app.spaceTabs).toHaveLength(tabs);
    expect(document.querySelector(".mobile")?.getAttribute("data-bars")).toBe("true");
    // The applet in front is marked in the switcher: the sidebar's, or the tab grid's.
    if (!wide) app.open("tabs");
    const current = () =>
      (wide ? page.getByRole("complementary", { name: copy.sidebar }) : page.getByRole("dialog"))
        .getByRole("navigation", { name: copy.applets })
        .getByRole("button", { name: copy.appletOpen("lara"), exact: true });
    await expect.element(current()).toHaveAttribute("aria-current", "true");
    // Whole screen stays a choice: there the applet takes all of it, no bars.
    app.close();
    await app.setPageLayout("whole");
    await expect
      .poll(() => document.querySelector(".mobile")?.getAttribute("data-bars"))
      .toBe("false");
    await expect
      .element(page.getByRole("navigation", { name: copy.applets }))
      .not.toBeInTheDocument();
  });
}

for (const wide of [false, true]) {
  test(`an applet's icon on ${wide ? "an iPad" : "a phone"}: its own, else its letter; picked with the space picker; back to its own`, async () => {
    const { app, transport } = await chrome({ wide, paired: true });
    await transport.invoke("applet_pair", {
      link: "ro-applet://pair?name=notes&base=https%3A%2F%2Fm.ts.net&secret=s",
    });
    const switcher = () => {
      if (!wide) app.open("tabs");
      return (
        wide ? page.getByRole("complementary", { name: copy.sidebar }) : page.getByRole("dialog")
      ).getByRole("navigation", { name: copy.applets });
    };
    let group = switcher();
    const lara = () => group.getByRole("button", { name: copy.appletOpen("lara"), exact: true });
    const notes = group.getByRole("button", { name: copy.appletOpen("notes"), exact: true });
    // Its own icon, fetched from native as a data: URL, shown only as an image.
    await expect
      .poll(() => lara().element().querySelector("img")?.getAttribute("src") ?? "")
      .toMatch(/^data:image\/svg\+xml;base64,/u);
    expect(transport.calls.some((call) => call.command === "applet_icon")).toBe(true);
    expect(lara().element().querySelector("svg")).toBeNull();
    // An applet with no icon of its own: its first letter, in the space tile style.
    await expect.element(notes).toHaveTextContent("N");
    expect(notes.element().querySelector(".space-mark")).not.toBeNull();

    // The edit action, by keyboard: Shift-F10 on the applet's button.
    (lara().element() as HTMLElement).focus();
    await userEvent.keyboard("{Shift>}{F10}{/Shift}");
    await page.getByRole("menuitem", { name: copy.editAppletIcon("lara") }).click();
    await expect.poll(() => app.sheet).toBe("appletIcon");
    const sheet = page.getByRole("dialog", { name: copy.appletIconTitle });
    await expect.element(sheet).toBeVisible();
    // The same choices a space has.
    await expect.element(sheet.getByRole("group", { name: copy.spaceColor })).toBeVisible();
    await expect.element(sheet.getByRole("group", { name: copy.spaceIcon })).toBeVisible();
    // No mark here means the applet's own icon, and says so.
    await expect
      .element(sheet.getByRole("button", { name: copy.appletOwnMark, exact: true }))
      .toHaveAttribute("aria-pressed", "true");
    await expect
      .element(sheet.getByRole("button", { name: copy.noIcon, exact: true }))
      .not.toBeInTheDocument();
    await sheet.getByRole("button", { name: copy.iconN(15) }).click();
    await sheet.getByRole("button", { name: copy.colorN(3) }).click();
    await sheet.getByRole("button", { name: copy.save }).click();
    await expect.poll(() => app.sheet).toBe(wide ? null : "tabs");
    const set = transport.calls.filter((call) => call.command === "applet_set_icon").at(-1);
    expect(set?.args).toEqual({ name: "lara", choice: { icon: { symbol: 14 }, color: 3 } });
    // The picked icon wins over its own.
    group = switcher();
    await expect.poll(() => lara().element().querySelector("img")).toBeNull();
    expect(lara().element().querySelector(".space-mark svg")).not.toBeNull();
    expect(lara().element().querySelector(".space-mark")?.getAttribute("data-hue")).toBe("3");

    // The edit action, by a secondary click; then back to the applet's own icon.
    const box = lara().element().getBoundingClientRect();
    lara()
      .element()
      .dispatchEvent(
        new PointerEvent("pointerdown", {
          bubbles: true,
          button: 2,
          clientX: box.left + 8,
          clientY: box.top + 8,
        }),
      );
    await page.getByRole("menuitem", { name: copy.editAppletIcon("lara") }).click();
    await page
      .getByRole("dialog", { name: copy.appletIconTitle })
      .getByRole("button", { name: copy.appletOwnIcon })
      .click();
    await expect.poll(() => app.sheet).toBe(wide ? null : "tabs");
    expect(
      transport.calls.filter((call) => call.command === "applet_set_icon").at(-1)?.args,
    ).toEqual({
      name: "lara",
      choice: null,
    });
    group = switcher();
    await expect.poll(() => lara().element().querySelector("img")).not.toBeNull();
  });
}

for (const wide of [false, true]) {
  test(`Essentials and applets on ${wide ? "an iPad" : "a phone"} are their icons alone: no ground, no name under them, two headed sections`, async () => {
    // One Essential with its site's icon; the others have none yet.
    pageIcons.take([
      { origin: "https://mail.proton.me", revision: "r1", rgba: raster(110, 74, 255) },
    ]);
    const { app, transport } = await chrome({ wide, paired: true });
    await transport.invoke("applet_pair", {
      link: "ro-applet://pair?name=notes&base=https%3A%2F%2Fm.ts.net&secret=s",
    });
    if (!wide) app.open("tabs");
    const scope = wide
      ? page.getByRole("complementary", { name: copy.sidebar })
      : page.getByRole("dialog");
    // Two sections, each with its own visible heading.
    await expect.element(scope.getByRole("heading", { name: copy.applets })).toBeVisible();
    await expect.element(scope.getByRole("heading", { name: copy.essentials })).toBeVisible();
    const essentials = scope.getByRole("region", { name: copy.essentials });
    const mail = essentials.getByRole("button", { name: "Proton Mail", exact: true });
    const calendar = essentials.getByRole("button", { name: "Calendar", exact: true });
    const group = scope.getByRole("navigation", { name: copy.applets });
    const lara = group.getByRole("button", { name: copy.appletOpen("lara"), exact: true });
    const notes = group.getByRole("button", { name: copy.appletOpen("notes"), exact: true });
    await expect.element(lara).toBeVisible();
    await expect.poll(() => lara.element().querySelector("img")).not.toBeNull();
    await expect.poll(() => mail.element().querySelector("canvas")).not.toBeNull();

    for (const tile of [mail, calendar, lara, notes]) {
      const button = tile.element() as HTMLElement;
      const box = button.getBoundingClientRect();
      // A 44-point target or more, named on the control, with no text shown.
      expect(box.width).toBeGreaterThanOrEqual(44);
      expect(box.height).toBeGreaterThanOrEqual(44);
      expect(button.querySelector(".title")).toBeNull();
      // No tile ground at rest.
      expect(getComputedStyle(button).backgroundColor).toBe("rgba(0, 0, 0, 0)");
    }
    // The site's icon is drawn large, about the size the grey square was,
    // and stands on no square of its own.
    const icon = mail.element().querySelector<HTMLElement>(".favicon")!.getBoundingClientRect();
    expect(icon.width).toBeGreaterThanOrEqual(40);
    const mailMark = mail.element().querySelector<HTMLElement>(".mark")!;
    expect(getComputedStyle(mailMark).backgroundColor).toBe("rgba(0, 0, 0, 0)");
    expect(mail.element().textContent?.trim()).toBe("");
    // The applet's own icon, as large, keeps its app-icon corners.
    const image = lara.element().querySelector("img")!;
    expect(image.getBoundingClientRect().width).toBeGreaterThanOrEqual(40);
    expect(parseFloat(getComputedStyle(image).borderTopLeftRadius)).toBeGreaterThanOrEqual(10);
    expect(lara.element().textContent?.trim()).toBe("");
    // A letter keeps a small ground, or it would not read: a site with no
    // icon, and an applet with none of its own.
    for (const [tile, letter] of [
      [calendar, "C"],
      [notes, "N"],
    ] as const) {
      const mark = tile.element().querySelector<HTMLElement>(".mark")!;
      expect(mark.textContent?.trim()).toBe(letter);
      expect(getComputedStyle(mark).backgroundColor).not.toBe("rgba(0, 0, 0, 0)");
    }
    const letter = notes.element().querySelector<HTMLElement>(".space-mark .text")!;
    expect(parseFloat(getComputedStyle(letter).fontSize)).toBeGreaterThanOrEqual(18);
    // Pressed and in front: a state layer, never a resting box.
    await calendar.click();
    if (!wide) app.open("tabs");
    await expect
      .poll(() => getComputedStyle(calendar.element()).backgroundColor)
      .not.toBe("rgba(0, 0, 0, 0)");
    expect(calendar.element().getAttribute("aria-current")).toBe("page");
  });
}

test("New tab stays put at the bottom: above the iPad sidebar's foot, in the iPhone tab grid's foot", async () => {
  const { app, transport, screen } = await chrome({ wide: true, paired: true });
  // The app's root fills the window, as `mobile.css` makes it do.
  screen.container.style.height = "820px";
  for (let at = 0; at < 30; at += 1)
    await transport.invoke("tab_open", { url: `https://e${at}.example/`, private: false });
  const sidebar = page.getByRole("complementary", { name: copy.sidebar });
  const newTab = sidebar.getByRole("button", { name: copy.newTab, exact: true });
  await expect.element(newTab).toBeVisible();
  const button = newTab.element() as HTMLElement;
  // Not in the scroller: the tab list scrolls above it.
  const scroller = sidebar.element().querySelector<HTMLElement>(".scroller")!;
  expect(scroller.contains(button)).toBe(false);
  await expect
    .poll(() => scroller.scrollHeight > scroller.clientHeight, {
      timeout: 3000,
    })
    .toBe(true);
  const top = button.getBoundingClientRect().top;
  scroller.scrollTop = scroller.scrollHeight;
  expect(button.getBoundingClientRect().top).toBe(top);
  // Directly above the foot's buttons.
  const foot = sidebar.element().querySelector<HTMLElement>(".foot")!.getBoundingClientRect();
  const box = button.getBoundingClientRect();
  expect(box.height).toBeGreaterThanOrEqual(44);
  expect(box.bottom).toBeLessThanOrEqual(foot.top);
  expect(foot.top - box.bottom).toBeLessThan(12);
  await newTab.click();
  await expect.poll(() => app.sheet).toBe("search");

  // On a phone, New tab is in the tab grid's foot, under whatever scrolls.
  app.close();
  await page.viewport(390, 844);
  app.open("tabs");
  const grid = page.getByRole("dialog");
  const phoneNew = grid.getByRole("button", { name: copy.newTab, exact: true });
  await expect.element(phoneNew).toBeVisible();
  expect(phoneNew.element().closest("footer")).not.toBeNull();
});

test("an applet icon that does not decode shows its first letter", async () => {
  const screen = await render(AppletMark, {
    applet: { name: "lara", iconChoice: null },
    image: "data:image/png;base64,AAAAAAAA",
  });
  await expect.poll(() => screen.container.querySelector("img")).toBeNull();
  expect(screen.container.querySelector(".space-mark")?.textContent).toContain("L");
});

test("a refused icon keeps the sheet open and says why", async () => {
  const { app, transport } = await chrome({ wide: true, paired: true });
  app.editAppletIcon("lara");
  const sheet = page.getByRole("dialog", { name: copy.appletIconTitle });
  await expect.element(sheet).toBeVisible();
  transport.failNext("applet_set_icon");
  await sheet.getByRole("button", { name: copy.iconN(2), exact: true }).click();
  await sheet.getByRole("button", { name: copy.save }).click();
  await expect.poll(() => app.notice).not.toBeNull();
  expect(app.sheet).toBe("appletIcon");
});

test("a tab card's long press keeps it as an Essential or moves it", async () => {
  const { app } = await chrome({ wide: false, paired: true });
  app.open("tabs");
  await expect.element(page.getByRole("dialog")).toBeVisible();
  const card = document.querySelector<HTMLElement>(".grid button.open")!;
  card.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  await expect.element(page.getByRole("menuitem", { name: copy.addToEssentials })).toBeVisible();
  await page.getByRole("menuitem", { name: copy.moveToSpace }).click();
  await expect.poll(() => app.sheet).toBe("move");
  await page.getByRole("button", { name: "Home" }).click();
  await expect.poll(() => app.currentSpace?.name).toBe("Home");
});

test("unlinked: one space of its own, and no Devices button", async () => {
  await chrome({ wide: true, paired: false });
  const sidebar = page.getByRole("complementary", { name: copy.sidebar });
  await expect
    .element(sidebar.getByRole("button", { name: "Personal", exact: true }))
    .toBeVisible();
  await expect
    .element(sidebar.getByRole("button", { name: copy.devices, exact: true }))
    .not.toBeInTheDocument();
});

test("Settings › Sync: careful deletes, and a restore moves the focus to the next row", async () => {
  const { app, transport } = await chrome({ wide: true, paired: true });
  transport.remote((library) =>
    library.trash.push({
      id: 2,
      removedAt: 1,
      by: "iPad",
      kind: "space",
      name: "Trips",
      spaceName: "Trips",
      count: 3,
    }),
  );
  app.open("settings");
  const dialog = page.getByRole("dialog");
  const careful = dialog.getByRole("switch", { name: copy.careful });
  await expect.element(careful).not.toBeChecked();
  await careful.click();
  await expect.element(careful).toBeChecked();
  const list = dialog.getByRole("list", { name: copy.recentlyRemoved });
  await expect.element(list).toBeVisible();
  await list.getByRole("button", { name: copy.restoreNamed("Team wiki") }).click();
  await expect
    .element(list.getByRole("button", { name: copy.restoreNamed("Team wiki") }))
    .not.toBeInTheDocument();
  await expect.poll(() => focused()?.getAttribute("aria-label")).toBe(copy.restoreNamed("Trips"));
  await expect.element(dialog.getByText("On your Mac", { exact: true })).not.toBeInTheDocument();
});

test("the space editor makes a space by keyboard, and Escape goes back to the tab grid", async () => {
  const { app } = await chrome({ wide: false, paired: true });
  app.open("tabs");
  await page.getByRole("button", { name: copy.newSpace }).click();
  const editor = page.getByRole("dialog", { name: copy.newSpaceTitle });
  await expect.element(editor).toBeVisible();
  expect(focused()?.tagName).toBe("INPUT");
  await userEvent.keyboard("Trips");
  await editor.getByRole("button", { name: copy.colorN(3) }).click();
  await expect
    .element(editor.getByRole("button", { name: copy.colorN(3) }))
    .toHaveAttribute("aria-pressed", "true");
  await editor.getByRole("button", { name: copy.create }).click();
  await expect.poll(() => app.currentSpace?.name).toBe("Trips");
  expect(app.sheet).toBe("tabs");
  app.editSpace(app.currentSpace!.id);
  await expect.element(page.getByRole("dialog", { name: copy.editSpaceTitle })).toBeVisible();
  await userEvent.keyboard("{Escape}");
  await expect.poll(() => app.sheet).toBe("tabs");
});
