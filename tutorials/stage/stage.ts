/**
 * The stage: one screen at a time, and a line above it that says on which device, what it is, and for a drawn picture
 * the day it was checked. ro's screens stay loaded while another shows, so their state carries on. Runs in the browser;
 * a tutorial calls window.__stage.show through tutorials/scenes.ts. The stage notes each drawn picture it shows, so the
 * suite can check that a step names every picture it shows (__stage.takeShown).
 */
import type { MacView } from "./mac.ts";
export interface Scene {
  /** laptop, studio: other Macs of the group, my-laptop and my-studio, on the same screens as the Mac. */
  readonly screen: "mac" | "laptop" | "studio" | "phone" | "picture";
  /** For a picture: its file under pictures/, and which frame it sits in. */
  readonly picture?: string;
  readonly frame?: "desk" | "phone";
  /** The line above the screen. */
  readonly device: string;
  readonly what: string;
  readonly checked?: string;
  /** For the phone: start it linked to the Mac. */
  readonly paired?: boolean;
  /** For the Mac: which of its screens, and whether it starts linked to my-iphone (kept from its first load). */
  readonly mac?: MacView;
  readonly linked?: boolean;
}

/** The pictures shown since the last call, in order. */
const shown: string[] = [];
function takeShown(): string[] {
  return shown.splice(0);
}

/** ro on the Mac: loaded once, linked or not as first asked. The laptop is always my-laptop, in my-mac's group; awake: my-mac is on; studio: my-studio is in the group too. The studio is always my-studio, once my-laptop is first. */
function macSrc(frame: HTMLIFrameElement, linked: boolean | undefined, awake = false, studio = false): string {
  if (frame.dataset.src !== undefined) return frame.dataset.src;
  const query = frame.id === "studio" ? "?group=studio" : frame.id === "laptop" ? "?group=member" + (awake ? "&awake" : "") + (studio ? "&studio" : "") : linked === true ? "?linked" : "";
  return "/tutorial/mac.html" + query;
}

async function macShow(frame: HTMLIFrameElement, view: MacView | undefined): Promise<void> {
  if (view === undefined) return;
  await (frame.contentWindow as unknown as { __mac: { show(v: MacView): Promise<void> } }).__mac.show(view);
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const isMac = (screen: Scene["screen"]) => screen === "mac" || screen === "laptop" || screen === "studio";
const frames = ["mac", "laptop", "studio", "picture-desk", "phone", "picture-phone"] as const;

function loaded(frame: HTMLIFrameElement, src: string): Promise<void> {
  if (frame.dataset.src === src) return Promise.resolve();
  frame.dataset.src = src;
  return new Promise((done) => {
    frame.addEventListener("load", () => done(), { once: true });
    frame.src = src;
  });
}

/** Waits until ro's page in a frame has mounted (its entry sets data-ready on its root). */
async function ready(frame: HTMLIFrameElement): Promise<void> {
  for (let i = 0; i < 400; i++) {
    if (frame.contentDocument?.documentElement.dataset.ready === "1") return;
    await new Promise((done) => setTimeout(done, 25));
  }
  throw new Error("the stage's " + frame.id + " page did not start");
}

async function show(scene: Scene): Promise<void> {
  const target =
    isMac(scene.screen) ? scene.screen : scene.screen === "phone" ? "phone" : scene.frame === "phone" ? "picture-phone" : "picture-desk";
  const frame = byId<HTMLIFrameElement>(target);
  if (isMac(scene.screen)) {
    await loaded(frame, macSrc(frame, scene.linked));
    await ready(frame);
    await macShow(frame, scene.mac);
    // Going back to the Mac gives ro's window the focus, and Settings › Your devices reads its state again then.
    frame.contentWindow?.dispatchEvent(new Event("focus"));
  } else if (scene.screen === "phone") {
    await loaded(frame, "/tutorial/phone.html" + (scene.paired === true ? "?paired" : ""));
    await ready(frame);
  } else {
    await loaded(frame, "/tutorial/pictures/" + scene.picture + ".html");
    shown.push(scene.picture ?? "");
  }
  for (const id of frames) byId(id).hidden = id !== target;
  byId("phone-frame").hidden = target !== "phone" && target !== "picture-phone";
  byId("where-device").textContent = scene.device;
  byId("where-what").textContent = scene.what;
  byId("where-checked").textContent = scene.checked ?? "";
}

/** Loads ro's screens before they show, so the two devices can talk from the start (a pairing link, an approval). */
async function preload(which: { readonly mac?: boolean; readonly phone?: boolean; readonly paired?: boolean; readonly linked?: boolean; readonly group?: boolean; readonly awake?: boolean; readonly studio?: boolean }): Promise<void> {
  if (which.group === true) {
    // my-mac, the first computer of a group, and my-laptop in it.
    await loaded(byId<HTMLIFrameElement>("mac"), "/tutorial/mac.html?group=first" + (which.studio === true ? "&studio" : ""));
    await ready(byId<HTMLIFrameElement>("mac"));
    await loaded(byId<HTMLIFrameElement>("laptop"), macSrc(byId<HTMLIFrameElement>("laptop"), false, which.awake === true, which.studio === true));
    await ready(byId<HTMLIFrameElement>("laptop"));
  } else if (which.mac === true) {
    await loaded(byId<HTMLIFrameElement>("mac"), macSrc(byId<HTMLIFrameElement>("mac"), which.linked));
    await ready(byId<HTMLIFrameElement>("mac"));
  }
  if (which.phone === true) {
    await loaded(byId<HTMLIFrameElement>("phone"), "/tutorial/phone.html" + (which.paired === true ? "?paired" : ""));
    await ready(byId<HTMLIFrameElement>("phone"));
  }
}

(window as unknown as { __stage: { show: typeof show; preload: typeof preload; takeShown: typeof takeShown } }).__stage = { show, preload, takeShown };
document.documentElement.dataset.ready = "1";
