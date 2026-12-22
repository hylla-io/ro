/**
 * What a tutorial says to the stage (tutorials/stage): which screen to show, and where ro's screens and the drawn
 * pictures are, as Playwright locators a Kit can tap.
 */
import type { FrameLocator, Page } from "./kit/pw.ts";
import { longDate, pictureById } from "./pictures.ts";

interface Scene {
  readonly screen: "mac" | "phone" | "picture";
  readonly picture?: string;
  readonly frame?: "desk" | "phone";
  readonly device: string;
  readonly what: string;
  readonly checked?: string;
  readonly paired?: boolean;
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

/** Loads ro's screens out of sight, so the Mac and the phone can talk before either shows. */
export async function preload(page: Page, which: { readonly mac?: boolean; readonly phone?: boolean; readonly paired?: boolean }): Promise<void> {
  await page.evaluate(async (w) => {
    await (window as unknown as { __stage: { preload(w: unknown): Promise<void> } }).__stage.preload(w);
  }, which);
}

/** ro on the Mac, at Settings › Sync. */
export async function showMac(page: Page): Promise<void> {
  await show(page, { screen: "mac", device: "On your Mac", what: "ro" });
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
export const phone = (page: Page): FrameLocator => page.frameLocator("#phone");
export const pictureDesk = (page: Page): FrameLocator => page.frameLocator("#picture-desk");
export const picturePhone = (page: Page): FrameLocator => page.frameLocator("#picture-phone");
