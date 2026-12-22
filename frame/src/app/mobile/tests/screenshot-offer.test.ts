import { describe, expect, test } from "vitest";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import {
  HIDDEN,
  LINGER_MS,
  nextOffer,
  OFFER_MS,
  offerShown,
  wakeAt,
  type Clock,
  type Offer,
  type OfferEvent,
} from "../model/screenshot-offer";

/** A clock that moves only when the test moves it. */
function fakeClock() {
  let now = 0;
  let next = 0;
  const timers = new Map<number, { at: number; run: () => void }>();
  const clock: Clock = {
    now: () => now,
    setTimeout: (run, ms) => {
      next += 1;
      timers.set(next, { at: now + ms, run });
      return next;
    },
    clearTimeout: (handle) => void timers.delete(handle as number),
  };
  return {
    clock,
    pending: () => timers.size,
    advance(ms: number) {
      now += ms;
      for (const [id, timer] of [...timers].sort((a, b) => a[1].at - b[1].at))
        if (timer.at <= now && timers.delete(id)) timer.run();
    },
  };
}

const run = (events: OfferEvent[], from: Offer = HIDDEN) => events.reduce(nextOffer, from);

describe("the bar's time", () => {
  // (name, events, expected state)
  const cases: [string, OfferEvent[], Offer][] = [
    [
      "a screenshot shows it",
      [{ type: "screenshot", at: 100, allowed: true }],
      { kind: "shown", until: 100 + OFFER_MS },
    ],
    [
      "turned off, a screenshot shows nothing",
      [{ type: "screenshot", at: 100, allowed: false }],
      HIDDEN,
    ],
    [
      "it goes by itself when its time is up",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "tick", at: OFFER_MS },
      ],
      HIDDEN,
    ],
    [
      "an early tick leaves it",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "tick", at: OFFER_MS - 1 },
      ],
      { kind: "shown", until: OFFER_MS },
    ],
    [
      "a second screenshot starts its time again",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "screenshot", at: 5000, allowed: true },
      ],
      { kind: "shown", until: 5000 + OFFER_MS },
    ],
    [
      "while the person is on it, time stands still",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "hold", at: 6000 },
        { type: "tick", at: 60000 },
      ],
      { kind: "held", left: OFFER_MS - 6000 },
    ],
    [
      "leaving it gives back what was left",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "hold", at: 1000 },
        { type: "release", at: 30000 },
      ],
      { kind: "shown", until: 30000 + OFFER_MS - 1000 },
    ],
    [
      "leaving it late still gives a few seconds",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "hold", at: OFFER_MS - 10 },
        { type: "release", at: 20000 },
      ],
      { kind: "shown", until: 20000 + LINGER_MS },
    ],
    [
      "a screenshot while held starts its time again, still held",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "hold", at: 7000 },
        { type: "screenshot", at: 7500, allowed: true },
      ],
      { kind: "held", left: OFFER_MS },
    ],
    [
      "close hides it, held or not",
      [{ type: "screenshot", at: 0, allowed: true }, { type: "hold", at: 10 }, { type: "close" }],
      HIDDEN,
    ],
    [
      "hold and release do nothing while it is hidden",
      [
        { type: "hold", at: 1 },
        { type: "release", at: 2 },
      ],
      HIDDEN,
    ],
    [
      "a screenshot not allowed leaves a shown bar as it is",
      [
        { type: "screenshot", at: 0, allowed: true },
        { type: "screenshot", at: 10, allowed: false },
      ],
      { kind: "shown", until: OFFER_MS },
    ],
  ];
  test.each(cases)("%s", (_name, events, expected) => {
    expect(run(events)).toEqual(expected);
  });

  test("it asks to be woken only while its time runs", () => {
    expect(wakeAt(HIDDEN)).toBeNull();
    expect(wakeAt({ kind: "held", left: 5 })).toBeNull();
    expect(wakeAt({ kind: "shown", until: 42 })).toBe(42);
    expect(offerShown(HIDDEN)).toBe(false);
    expect(offerShown({ kind: "held", left: 5 })).toBe(true);
  });
});

describe("the bar in the chrome", () => {
  async function start() {
    const transport = createMockTransport();
    const time = fakeClock();
    const app = new MobileController(transport, time.clock);
    await app.start();
    return { app, transport, time };
  }

  test("a screenshot shows it, the bars come for it, and it goes by itself", async () => {
    const { app, transport, time } = await start();
    expect(app.navigationShown).toBe(false);
    transport.command("screenshot");
    expect(app.offer.kind).toBe("shown");
    expect(app.navigationShown).toBe(true);
    time.advance(OFFER_MS - 1);
    expect(app.offer.kind).toBe("shown");
    time.advance(1);
    expect(app.offer).toEqual(HIDDEN);
    expect(time.pending()).toBe(0);
    app.dispose();
  });

  test("held, it stays; let go, it goes after what was left", async () => {
    const { app, transport, time } = await start();
    transport.command("screenshot");
    time.advance(2000);
    app.holdOffer(true);
    time.advance(60000);
    expect(app.offer.kind).toBe("held");
    app.holdOffer(false);
    time.advance(OFFER_MS - 2000 - 1);
    expect(app.offer.kind).toBe("shown");
    time.advance(1);
    expect(app.offer).toEqual(HIDDEN);
    app.dispose();
  });

  test("the setting off, or a sheet open, means no bar", async () => {
    const { app, transport } = await start();
    await app.setReportAfterScreenshot(false);
    expect(app.state.settings.reportAfterScreenshot).toBe(false);
    transport.command("screenshot");
    expect(app.offer).toEqual(HIDDEN);
    await app.setReportAfterScreenshot(true);
    app.open("settings");
    transport.command("screenshot");
    expect(app.offer).toEqual(HIDDEN);
    app.dispose();
  });

  test("turning the setting off takes a shown bar away", async () => {
    const { app, transport } = await start();
    transport.command("screenshot");
    await app.setReportAfterScreenshot(false);
    expect(app.offer).toEqual(HIDDEN);
    app.dispose();
  });

  test("its button opens a fault report that asks for the picture first", async () => {
    const { app, transport, time } = await start();
    transport.command("screenshot");
    app.reportScreenshot();
    expect(app.offer).toEqual(HIDDEN);
    expect(time.pending()).toBe(0);
    expect(app.sheet).toBe("report");
    expect(app.reporting).toBe("fault");
    expect(app.reportPictureFirst).toBe(true);
    // Settings' own entry asks in the usual order.
    app.close();
    app.open("settings");
    app.openReport("fault");
    expect(app.reportPictureFirst).toBe(false);
    app.dispose();
  });

  test("native is told nothing: the bar is the chrome's alone", async () => {
    const { app, transport } = await start();
    const before = transport.calls.length;
    transport.command("screenshot");
    app.holdOffer(true);
    app.holdOffer(false);
    app.closeOffer();
    expect(transport.calls.slice(before)).toEqual([]);
    app.dispose();
  });
});
