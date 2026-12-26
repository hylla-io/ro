// From hylla-io/lara at 525f58d, tutorials/kit.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: the pen, finger, palm, drag and handle gestures and Lära's menu are left out; choose() for a list box is new; a tap inside a frame is read in that frame, and the ring follows a control inside one.
/**
 * The kit a tutorial's steps act through. Recording (paced), it makes each action visible: a pointer dot that moves to
 * a control before a tap and a ring round it, typing at a person's speed, and a short label for a key. In the browser
 * suite (not paced) the same calls act at once with no drawing, and every wait is for a state, never for time.
 */
import type { Locator, Page } from "./pw.ts";
import { type Device, VIEWPORTS } from "./format.ts";

export type Target = string | Locator;

export interface Kit {
  readonly page: Page;
  /** The fixture server's address, such as http://127.0.0.1:52011. */
  readonly base: string;
  readonly device: Device;
  /** True while recording: actions are shown and take a person's time. */
  readonly paced: boolean;
  /** Opens a path on the fixture server and waits until the page has settled. */
  go(path: string): Promise<void>;
  /** Moves the pointer dot to the target, rings it, then presses it. */
  tap(target: Target): Promise<void>;
  /** Taps a field, then types into it at a person's speed. */
  type(target: Target, text: string): Promise<void>;
  /** Points at a list box (a select) and picks the option with this label. */
  choose(target: Target, label: string): Promise<void>;
  /** Presses a key, with a label naming it (Escape, Enter, ⌘Z). */
  key(key: string, label?: string): Promise<void>;
  /** Drags a slider's thumb to a fraction of its width from the left (0 to 1), as a finger does. */
  slide(target: Target, fraction: number): Promise<void>;
  /** Waits until the target shows (and holds the text), then rings it so the eye goes there. */
  see(target: Target, text?: string | RegExp): Promise<void>;
  /** Waits for a state; fails with the words given when it does not come. */
  until(what: string, test: () => Promise<boolean>, ms?: number): Promise<void>;
  /** A short label at the bottom of the screen, for a gesture or a key that cannot be seen. */
  label(text: string): Promise<void>;
  /** Fails the step with words when a condition is false. */
  check(cond: unknown, message: string): void;
  /** Recording: the ring, the dot and the label go, as a new sentence starts or a still is taken. */
  rest(): Promise<void>;
  /** Recording: the sync mark takes the colour of beat n (counted over the whole tutorial). */
  mark(n: number): Promise<void>;
}

/** The two colours of the sync mark, by beat: the recorder finds each beat's start in the video by its change. */
export const SYNC_COLOURS = ["rgb(230, 20, 20)", "rgb(20, 20, 230)"] as const;

/**
 * Runs in the page: puts the drawing layer in once per document; nothing in it takes a touch. The sync mark shows the
 * beat's colour. It also keeps the ring on what it marks (__tutTrack): the ring follows its control as it moves, and goes
 * at once when the control goes (hidden, faded out, taken off the page), so it never rings an empty place.
 */
function ensureLayer(sync: string | null): void {
  const w = window as unknown as { __tutTrack?: (e: Element | null) => void };
  if (w.__tutTrack === undefined) {
    let target: Element | null = null;
    let raf = 0;
    const step = (): void => {
      raf = 0;
      const ring = document.getElementById("tut-ring");
      if (target === null || ring === null) return;
      const r = target.getBoundingClientRect();
      let opacity = 1;
      for (let n: Element | null = target; n !== null; n = n.parentElement) opacity *= Number(getComputedStyle(n).opacity);
      const shown = target.isConnected && r.width > 0 && r.height > 0 && opacity > 0.35 && getComputedStyle(target).visibility !== "hidden";
      if (!shown) {
        ring.style.transition = "none";
        ring.style.opacity = "0";
        target = null;
        return;
      }
      // A control inside a frame (ro's screens on the stage) gives its place in that frame: add where the frame sits.
      let left = r.left;
      let top = r.top;
      for (let v = target.ownerDocument.defaultView; v !== null && v !== window && v !== v.parent; v = v.parent as Window & typeof globalThis) {
        const f = v.frameElement?.getBoundingClientRect();
        left += f?.left ?? 0;
        top += f?.top ?? 0;
      }
      Object.assign(ring.style, { left: left - 5 + "px", top: top - 5 + "px", width: r.width + 4 + "px", height: r.height + 4 + "px" });
      raf = requestAnimationFrame(step);
    };
    w.__tutTrack = (e) => {
      target = e;
      if (raf !== 0) cancelAnimationFrame(raf);
      raf = e === null ? 0 : requestAnimationFrame(step);
    };
  }
  const old = document.getElementById("tut-sync");
  if (old) {
    old.style.background = sync ?? "transparent";
    return;
  }
  if (document.getElementById("tut-layer")) return;
  const layer = document.createElement("div");
  layer.id = "tut-layer";
  layer.setAttribute("aria-hidden", "true");
  Object.assign(layer.style, { position: "fixed", inset: "0", pointerEvents: "none", zIndex: "2147483647", overflow: "hidden" });
  const dot = document.createElement("div");
  dot.id = "tut-dot";
  Object.assign(dot.style, { position: "absolute", left: "0", top: "0", width: "30px", height: "30px", margin: "-15px 0 0 -15px", borderRadius: "50%", background: "rgba(24,24,27,.32)", border: "2px solid rgba(255,255,255,.95)", boxShadow: "0 1px 6px rgba(0,0,0,.35)", opacity: "0", transition: "left .45s ease, top .45s ease, opacity .2s, transform .12s" });
  const ring = document.createElement("div");
  ring.id = "tut-ring";
  Object.assign(ring.style, { position: "absolute", border: "3px solid #e8890c", borderRadius: "12px", opacity: "0", transition: "opacity .2s", boxShadow: "0 0 0 3px rgba(232,137,12,.25)" });
  const chip = document.createElement("div");
  chip.id = "tut-chip";
  Object.assign(chip.style, { position: "absolute", left: "50%", bottom: "28px", transform: "translateX(-50%)", padding: "9px 16px", borderRadius: "20px", background: "rgba(17,17,19,.86)", color: "#fff", font: "600 17px/1.2 -apple-system, system-ui, sans-serif", opacity: "0", transition: "opacity .2s", whiteSpace: "nowrap" });
  // The sync mark: a small square in the top-left corner, one colour a beat, painted out of the made video (scripts/tutorials.ts).
  const mark = document.createElement("div");
  mark.id = "tut-sync";
  Object.assign(mark.style, { position: "absolute", left: "2px", top: "2px", width: "8px", height: "8px", background: sync ?? "transparent" });
  layer.append(ring, dot, chip, mark);
  document.body.append(layer);
}

/** Runs in the page: the dot to a point (shown), or hidden. */
function moveDot(a: { x: number; y: number; size: number; show: boolean; jump: boolean }): void {
  const dot = document.getElementById("tut-dot");
  if (!dot) return;
  if (a.jump) dot.style.transition = "opacity .2s, transform .12s";
  dot.style.width = dot.style.height = a.size + "px";
  dot.style.margin = -a.size / 2 + "px 0 0 " + -a.size / 2 + "px";
  dot.style.left = a.x + "px";
  dot.style.top = a.y + "px";
  dot.style.background = "rgba(24,24,27,.32)";
  dot.style.opacity = a.show ? "1" : "0";
  if (a.jump) {
    void dot.offsetWidth;
    dot.style.transition = "left .45s ease, top .45s ease, opacity .2s, transform .12s";
  }
}

/** Runs in the page: the dot goes at once, without its fade (the control it pressed has gone, and so has the place). */
function dropDot(): void {
  const dot = document.getElementById("tut-dot");
  if (!dot) return;
  dot.style.transition = "none";
  dot.style.opacity = "0";
  dot.style.transform = "scale(1)";
  void dot.offsetWidth;
  dot.style.transition = "left .45s ease, top .45s ease, opacity .2s, transform .12s";
}

function pressDot(down: boolean): void {
  const dot = document.getElementById("tut-dot");
  if (dot) dot.style.transform = down ? "scale(.7)" : "scale(1)";
}

/**
 * Runs in the page: the ring round a box, or no ring. It goes at once, never with a fade: a tap that moves the page or
 * closes a menu would leave a fading ring on an empty place.
 */
function showRing(r: { x: number; y: number; w: number; h: number } | null): void {
  const ring = document.getElementById("tut-ring");
  if (!ring) return;
  (window as unknown as { __tutTrack?: (e: Element | null) => void }).__tutTrack?.(null);
  if (r === null) {
    ring.style.transition = "none";
    ring.style.opacity = "0";
    return;
  }
  ring.style.transition = "opacity .2s";
  Object.assign(ring.style, { left: r.x - 5 + "px", top: r.y - 5 + "px", width: r.w + 4 + "px", height: r.h + 4 + "px", opacity: "1" });
}

/** Runs in the page: brings a control wholly into view (centred) when part of it is outside; one in view stays put. */
function wholeInView(e: Element): void {
  // First into sight within any box that scrolls (a menu, a sheet), as the browser's own if-needed scroll does.
  (e as Element & { scrollIntoViewIfNeeded?: (center?: boolean) => void }).scrollIntoViewIfNeeded?.(false);
  const r = e.getBoundingClientRect();
  if (r.height >= innerHeight || r.width >= innerWidth) {
    if (r.bottom <= 0 || r.top >= innerHeight) e.scrollIntoView({ block: "start", inline: "nearest", behavior: "instant" as ScrollBehavior });
    return;
  }
  if (r.top < 0 || r.left < 0 || r.bottom > innerHeight || r.right > innerWidth) e.scrollIntoView({ block: "center", inline: "nearest", behavior: "instant" as ScrollBehavior });
}

function showChip(text: string | null): void {
  const chip = document.getElementById("tut-chip");
  if (!chip) return;
  if (text !== null) chip.textContent = text;
  chip.style.opacity = text === null ? "0" : "1";
}

export interface KitOptions {
  readonly base: string;
  readonly device: Device;
  readonly paced: boolean;
}

const SPEED = { typeMs: 55, moveMs: 380, ringMs: 650, labelMs: 1300 };

export function createKit(page: Page, options: KitOptions): Kit {
  const { base, device, paced } = options;
  let at = { x: VIEWPORTS[device].width / 2, y: VIEWPORTS[device].height * 0.7 };
  const loc = (t: Target): Locator => (typeof t === "string" ? page.locator(t).first() : t);
  /** The sync mark's colour now: kept here, so a new document shows it too. */
  let sync: string | null = null;
  const layer = async () => {
    if (paced) await page.evaluate(ensureLayer, sync);
  };
  const until = async (what: string, test: () => Promise<boolean>, ms = 15_000): Promise<void> => {
    const end = Date.now() + ms;
    for (;;) {
      if (await test()) return;
      if (Date.now() > end) throw new Error("timed out waiting: " + what);
      await new Promise((done) => setTimeout(done, 50));
    }
  };
  /** The dot glides to the middle of the target and the ring shows round it. */
  const point = async (l: Locator): Promise<void> => {
    if (!paced) return;
    // One step in the page (a control that is drawn anew meanwhile is found again by the locator, not lost mid-scroll).
    await l.evaluate(wholeInView);
    const box = await l.boundingBox();
    if (box === null) return;
    await layer();
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    // The dot comes in from close by: a glide from the far side of the screen would cross other controls, and read as
    // if one of them were chosen.
    if (Math.hypot(at.x - x, at.y - y) > 60) at = { x: Math.min(VIEWPORTS[device].width - 20, x + 26), y: Math.min(VIEWPORTS[device].height - 20, y + 34) };
    await page.evaluate(moveDot, { x: at.x, y: at.y, size: 30, show: true, jump: true });
    await page.evaluate(moveDot, { x, y, size: 30, show: true, jump: false });
    at = { x, y };
    await page.waitForTimeout(SPEED.moveMs);
    await page.evaluate(showRing, { x: box.x, y: box.y, w: box.width, h: box.height });
    await page.waitForTimeout(220);
    await page.evaluate(pressDot, true);
    await page.waitForTimeout(120);
    // The ring goes at the press: a tap that closes a menu or moves the page would leave it round nothing.
    await page.evaluate(showRing, null);
  };
  /** The dot lifts where it pressed, and fades; when the control has gone (the page moved on), it goes at once. */
  const release = async (gone = false): Promise<void> => {
    if (!paced) return;
    if (gone) {
      await page.evaluate(dropDot).catch(() => undefined);
      return;
    }
    await page.evaluate(pressDot, false).catch(() => undefined);
    // A short lift, then the dot goes at once: a fade would leave it over whatever the tap brought (a bar that moved).
    await page.waitForTimeout(100);
    await page.evaluate(dropDot).catch(() => undefined);
  };
  const kit: Kit = {
    page,
    base,
    device,
    paced,
    async go(path) {
      await page.goto(base + path);
      await page.waitForLoadState("networkidle");
      await layer();
    },
    async tap(target) {
      const l = loc(target);
      await l.waitFor({ state: "visible" });
      await point(l);
      // Held as it is now: a locator would wait for a control that the tap takes away.
      const held = paced ? await l.elementHandle().catch(() => null) : null;
      await l.click();
      // Gone: the control is taken off the page, or something else now lies where it was pressed (a view opened over it).
      const p = at;
      // The point is on the top page; a control inside a frame (ro's screens sit in frames on the stage) reads it on its own.
      const gone = held !== null && !(await held.evaluate((e, q) => {
        const f = window.frameElement?.getBoundingClientRect();
        const top = document.elementFromPoint(q.x - (f?.left ?? 0), q.y - (f?.top ?? 0));
        return e.isConnected && top !== null && (top === e || e.contains(top) || top.contains(e));
      }, p).catch(() => false));
      await held?.dispose().catch(() => undefined);
      await release(gone);
    },
    async type(target, text) {
      const l = loc(target);
      await kit.tap(l);
      // What a field holds already (a page's old name) is cleared first, as a person selects it and types over it.
      if (paced) {
        await l.fill("");
        await l.pressSequentially(text, { delay: SPEED.typeMs });
      }
      else await l.fill(text);
    },
    async key(key, label) {
      if (paced) {
        await layer();
        await page.evaluate(showChip, label ?? key);
        await page.waitForTimeout(450);
      }
      await page.keyboard.press(key);
      if (paced) {
        await page.waitForTimeout(SPEED.labelMs - 450);
        await page.evaluate(showChip, null).catch(() => undefined);
      }
    },
    async choose(target, label) {
      const l = loc(target);
      await l.waitFor({ state: "visible" });
      await point(l);
      await l.selectOption({ label });
      if (paced) {
        await layer();
        await page.evaluate(showChip, label);
        await page.waitForTimeout(SPEED.labelMs - 450);
        await page.evaluate(showChip, null).catch(() => undefined);
      }
      await release();
    },
    async slide(target, fraction) {
      const l = loc(target);
      await l.waitFor({ state: "visible" });
      await l.scrollIntoViewIfNeeded();
      const box = await l.boundingBox();
      if (box === null) throw new Error("the slider has no box");
      const x = box.x + box.width * Math.min(1, Math.max(0, fraction));
      const y = box.y + box.height / 2;
      // Where the thumb is now: a tap on the track alone is not taken by every browser as a change.
      const from = await l.evaluate((e) => {
        const i = e as HTMLInputElement;
        const lo = Number(i.min || 0);
        const hi = Number(i.max || 100);
        return hi > lo ? (Number(i.value) - lo) / (hi - lo) : 0.5;
      });
      const x0 = box.x + box.width * from;
      if (paced) {
        await layer();
        await page.evaluate(moveDot, { x: at.x, y: at.y, size: 30, show: true, jump: true });
        await page.evaluate(moveDot, { x: x0, y, size: 30, show: true, jump: false });
        await page.waitForTimeout(SPEED.moveMs);
        await page.evaluate(showRing, { x: box.x, y: box.y, w: box.width, h: box.height });
        await page.waitForTimeout(260);
        await page.evaluate(pressDot, true);
        await page.waitForTimeout(140);
        await page.evaluate(showRing, null);
      }
      // The thumb is moved in steps, an input event each, then one change when it is let go, as a drag gives. (WebKit
      // headless does not keep a mouse drag on a range: the change it fires carries the old value.)
      const steps = 10;
      for (let k = 1; k <= steps; k++) {
        const xi = x0 + ((x - x0) * k) / steps;
        await l.evaluate((e, f) => {
          const i = e as HTMLInputElement;
          const lo = Number(i.min || 0);
          const hi = Number(i.max || 100);
          i.value = String(lo + (hi - lo) * f);
          i.dispatchEvent(new Event("input", { bubbles: true }));
        }, (xi - box.x) / box.width);
        if (paced) {
          await page.evaluate(moveDot, { x: xi, y, size: 30, show: true, jump: true });
          await page.waitForTimeout(40);
        }
      }
      await l.evaluate((e) => e.dispatchEvent(new Event("change", { bubbles: true })));
      at = { x, y };
      await release();
    },
    async see(target, text) {
      const l = loc(target);
      await l.waitFor({ state: "visible" });
      if (text !== undefined) {
        const wants = (s: string) => (typeof text === "string" ? s.includes(text) : text.test(s));
        await until("the words " + String(text) + " in " + String(typeof target === "string" ? target : "the target"), async () => wants((await l.textContent().catch(() => "")) ?? ""));
      }
      if (paced) {
        await l.evaluate(wholeInView);
        const box = await l.boundingBox();
        if (box !== null) {
          await layer();
          await page.evaluate(showRing, { x: box.x, y: box.y, w: box.width, h: box.height });
          // The ring keeps to what it marks: it follows it, and goes when it goes.
          await l.evaluate((e) => ((window.top ?? window) as unknown as { __tutTrack?: (e: Element | null) => void }).__tutTrack?.(e)).catch(() => undefined);
          // The ring stays while its sentence is said: the next beat, or the next action, takes it away.
          await page.waitForTimeout(SPEED.ringMs);
        }
      }
    },
    until,
    async label(text) {
      if (!paced) return;
      await layer();
      await page.evaluate(showChip, text);
      await page.waitForTimeout(SPEED.labelMs);
      await page.evaluate(showChip, null);
    },
    check(cond, message) {
      if (!cond) throw new Error(message);
    },
    async mark(n) {
      if (!paced) return;
      sync = SYNC_COLOURS[n % 2]!;
      await page.evaluate(ensureLayer, sync).catch(() => undefined);
    },
    async rest() {
      if (!paced) return;
      await page.evaluate(() => {
        (window as unknown as { __tutTrack?: (e: Element | null) => void }).__tutTrack?.(null);
        for (const id of ["tut-ring", "tut-dot", "tut-chip"]) {
          const e = document.getElementById(id);
          if (e) e.style.opacity = "0";
        }
      }).catch(() => undefined);
    },
  };
  return kit;
}
