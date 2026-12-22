/**
 * The stage: one screen at a time, and a line above it that says on which device, what it is, and for a drawn picture
 * the day it was checked. ro's screens stay loaded while another shows, so their state carries on. Runs in the browser;
 * a tutorial calls window.__stage.show through tutorials/scenes.ts.
 */
export interface Scene {
  readonly screen: "mac" | "phone" | "picture";
  /** For a picture: its file under pictures/, and which frame it sits in. */
  readonly picture?: string;
  readonly frame?: "desk" | "phone";
  /** The line above the screen. */
  readonly device: string;
  readonly what: string;
  readonly checked?: string;
  /** For the phone: start it linked to the Mac. */
  readonly paired?: boolean;
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const frames = ["mac", "picture-desk", "phone", "picture-phone"] as const;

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
    scene.screen === "mac" ? "mac" : scene.screen === "phone" ? "phone" : scene.frame === "phone" ? "picture-phone" : "picture-desk";
  const frame = byId<HTMLIFrameElement>(target);
  if (scene.screen === "mac") {
    await loaded(frame, "/tutorial/mac.html");
    await ready(frame);
  } else if (scene.screen === "phone") {
    await loaded(frame, "/tutorial/phone.html" + (scene.paired === true ? "?paired" : ""));
    await ready(frame);
  } else {
    await loaded(frame, "/tutorial/pictures/" + scene.picture + ".html");
  }
  for (const id of frames) byId(id).hidden = id !== target;
  byId("phone-frame").hidden = target !== "phone" && target !== "picture-phone";
  byId("where-device").textContent = scene.device;
  byId("where-what").textContent = scene.what;
  byId("where-checked").textContent = scene.checked ?? "";
}

/** Loads ro's screens before they show, so the two devices can talk from the start (a pairing link, an approval). */
async function preload(which: { readonly mac?: boolean; readonly phone?: boolean; readonly paired?: boolean }): Promise<void> {
  if (which.mac === true) {
    await loaded(byId<HTMLIFrameElement>("mac"), "/tutorial/mac.html");
    await ready(byId<HTMLIFrameElement>("mac"));
  }
  if (which.phone === true) {
    await loaded(byId<HTMLIFrameElement>("phone"), "/tutorial/phone.html" + (which.paired === true ? "?paired" : ""));
    await ready(byId<HTMLIFrameElement>("phone"));
  }
}

(window as unknown as { __stage: { show: typeof show; preload: typeof preload } }).__stage = { show, preload };
document.documentElement.dataset.ready = "1";
