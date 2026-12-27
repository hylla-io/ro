/**
 * What a tutorial says to the stage (tutorials/stage): which screen to show, and where ro's screens and the drawn
 * pictures are, as Playwright locators a Kit can tap.
 */
import type { FrameLocator, Page } from "./kit/pw.ts";
import { longDate, pictureById } from "./pictures.ts";

/** Which of the Mac's screens (tutorials/stage/mac.ts): Settings at a section, or the browser window with a page. */
export type MacView =
  | { readonly screen: "settings"; readonly section: string }
  | { readonly screen: "browser"; readonly page?: "plain" | "not-private" }
  | { readonly screen: "work" };

interface Scene {
  readonly screen: "mac" | "laptop" | "studio" | "phone" | "picture";
  readonly picture?: string;
  readonly frame?: "desk" | "phone";
  readonly device: string;
  readonly what: string;
  readonly checked?: string;
  readonly paired?: boolean;
  readonly mac?: MacView;
  readonly linked?: boolean;
}

async function show(page: Page, scene: Scene): Promise<void> {
  await page.evaluate(async (s) => {
    await (window as unknown as { __stage: { show(s: unknown): Promise<void> } }).__stage.show(s);
  }, scene);
}

/** Opens the stage: the first thing a tutorial's setup does. */
export async function openStage(page: Page, base: string): Promise<void> {
  await page.goto(base + "/tutorial/stage.html");
  await page.waitForFunction(() => document.documentElement.dataset.ready === "1");
}

/**
 * Loads ro's screens out of sight, so the Mac and the phone can talk before either shows. linked: the Mac starts
 * linked to my-iphone; paired: the phone starts linked to the Mac; group: the Mac is my-mac, the first computer of a
 * group with my-iphone and my-laptop, its recovery code not saved yet, and my-laptop loads too (showLaptop); awake: my-laptop finds my-mac on;
 * studio: my-studio is in the group too (showStudio).
 */
export async function preload(page: Page, which: { readonly mac?: boolean; readonly phone?: boolean; readonly paired?: boolean; readonly linked?: boolean; readonly group?: boolean; readonly awake?: boolean; readonly studio?: boolean }): Promise<void> {
  await page.evaluate(async (w) => {
    await (window as unknown as { __stage: { preload(w: unknown): Promise<void> } }).__stage.preload(w);
  }, which);
}

/** ro on the Mac: the screen it last showed (Settings › Your devices at first), or the one named. device: the words above it. */
export async function showMac(page: Page, view?: MacView, device = "On your Mac"): Promise<void> {
  await show(page, { screen: "mac", device, what: "ro", ...(view === undefined ? {} : { mac: view }) });
}

/** ro on my-laptop, another Mac in the group (after preload with group). */
export async function showLaptop(page: Page, view?: MacView): Promise<void> {
  await show(page, { screen: "laptop", device: "On my-laptop, another Mac of yours", what: "ro", ...(view === undefined ? {} : { mac: view }) });
}

/** ro on my-studio, a third Mac in the group, once my-laptop is first: it heard that my-mac says so too (tutorials/stage/mac-group.ts). */
export async function showStudio(page: Page, view?: MacView): Promise<void> {
  await show(page, { screen: "studio", device: "On my-studio, a third Mac of yours", what: "ro", ...(view === undefined ? {} : { mac: view }) });
}

/** my-mac works on my-laptop's request, or is done with it (tutorials/stage/mac-work.ts). */
export async function firstMac(page: Page, phase: "working" | "found"): Promise<void> {
  const frame = page.frames().find((f) => f.url().includes("group=first"));
  if (frame === undefined) throw new Error("my-mac is not on the stage");
  await frame.evaluate((p) => (window as unknown as { __work: { step(p: string): void } }).__work.step(p), phase);
}

/** The drawn pictures shown since the last call (the suite checks each step names its own). */
export async function takeShown(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { __stage: { takeShown(): string[] } }).__stage.takeShown());
}

/** Runs a function in ro's phone page: what native would send it, such as a screenshot taken (tutorials/stage/phone.ts). */
export async function onPhone(page: Page, what: "screenshot"): Promise<void> {
  const frame = page.frames().find((f) => f.url().includes("/tutorial/phone.html"));
  if (frame === undefined) throw new Error("the phone is not on the stage");
  await frame.evaluate((command) => (window as unknown as { __tutPhone: { transport: { command(c: string): void } } }).__tutPhone.transport.command(command), what);
}

/** ro on the iPhone; paired: it starts linked to the Mac. */
export async function showPhone(page: Page, paired = false): Promise<void> {
  await show(page, { screen: "phone", device: "On your iPhone", what: "ro", paired });
}

/** A drawn picture of a screen that is not ro's, with the day it was checked above it. */
export async function showPicture(page: Page, id: string, frame?: "desk" | "phone"): Promise<void> {
  const p = pictureById(id);
  const where = frame ?? p.frame;
  await show(page, {
    screen: "picture",
    picture: id,
    frame: where,
    device: where === "desk" ? "On your Mac" : "On your iPhone",
    what: p.what + " (a drawing)",
    checked: "Checked on " + longDate(p.checkedOn),
  });
}

export const mac = (page: Page): FrameLocator => page.frameLocator("#mac");
export const laptop = (page: Page): FrameLocator => page.frameLocator("#laptop");
export const studio = (page: Page): FrameLocator => page.frameLocator("#studio");
export const phone = (page: Page): FrameLocator => page.frameLocator("#phone");
export const pictureDesk = (page: Page): FrameLocator => page.frameLocator("#picture-desk");
export const picturePhone = (page: Page): FrameLocator => page.frameLocator("#picture-phone");
