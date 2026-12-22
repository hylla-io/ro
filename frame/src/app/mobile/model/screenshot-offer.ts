/*
 * The bar a screenshot brings on iPhone and iPad: "Report a fault with this
 * picture?". ro is told only that a screenshot was taken, never the picture;
 * the bar offers the report sheet, where the person picks it from Photos.
 *
 * As plain data with the time passed in, so every rule is tested without a
 * clock: it shows for a few seconds and then goes by itself; it never shows
 * while the person has turned it off or is already writing a report; while
 * the person is on it (focus or a finger) its time stands still, so it never
 * goes from under them; when they leave it, it stays a little longer.
 */

/** How long the bar stays when nobody touches it. */
export const OFFER_MS = 8000;
/** The least it stays after the person leaves it. */
export const LINGER_MS = 3000;

export type Offer =
  | { kind: "hidden" }
  /** Shown, and goes at `until` (ms on the caller's clock). */
  | { kind: "shown"; until: number }
  /** Shown, its time stopped with `left` ms to go. */
  | { kind: "held"; left: number };

export type OfferEvent =
  /** A screenshot was taken while ro was in front. `allowed`: the setting
   *  is on and no report sheet is open. */
  | { type: "screenshot"; at: number; allowed: boolean }
  /** The clock reached a time the bar asked to be woken at. */
  | { type: "tick"; at: number }
  /** Focus or a finger is on the bar. */
  | { type: "hold"; at: number }
  /** Focus or the finger left it. */
  | { type: "release"; at: number }
  /** Its close control, its button, or the setting turned off. */
  | { type: "close" };

export const HIDDEN: Offer = { kind: "hidden" };

export function nextOffer(offer: Offer, event: OfferEvent): Offer {
  switch (event.type) {
    case "screenshot":
      if (!event.allowed) return offer;
      // A new screenshot starts its time again, unless the person is on it.
      return offer.kind === "held"
        ? { kind: "held", left: OFFER_MS }
        : { kind: "shown", until: event.at + OFFER_MS };
    case "tick":
      return offer.kind === "shown" && event.at >= offer.until ? HIDDEN : offer;
    case "hold":
      return offer.kind === "shown"
        ? { kind: "held", left: Math.max(0, offer.until - event.at) }
        : offer;
    case "release":
      return offer.kind === "held"
        ? { kind: "shown", until: event.at + Math.max(offer.left, LINGER_MS) }
        : offer;
    case "close":
      return HIDDEN;
  }
}

/** When the caller should send the next tick; null when no time runs. */
export function wakeAt(offer: Offer): number | null {
  return offer.kind === "shown" ? offer.until : null;
}

export const offerShown = (offer: Offer): boolean => offer.kind !== "hidden";

/** The clock the controller runs the bar's time on; tests hand in their own. */
export type Clock = {
  now(): number;
  setTimeout(run: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
};

export const systemClock: Clock = {
  now: () => Date.now(),
  setTimeout: (run, ms) => setTimeout(run, ms),
  clearTimeout: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};
