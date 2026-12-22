/**
 * Dates as things change: every checked-on day (a tutorial's, a drawn picture's, a cited doc's) must be at most
 * MAX_AGE_DAYS old. The clock is passed in, so the test reads a fixed day and the check reads today.
 */
export const MAX_AGE_DAYS = 90;

export interface Clock {
  /** Today, YYYY-MM-DD, in UTC. */
  today(): string;
}

export const systemClock: Clock = { today: () => new Date().toISOString().slice(0, 10) };

/** Whole days from one YYYY-MM-DD to another (negative when the second is earlier). */
export function daysBetween(from: string, to: string): number {
  const at = (d: string) => {
    const ms = Date.parse(d + "T00:00:00Z");
    if (Number.isNaN(ms)) throw new Error("tutorials: not a day: " + d);
    return ms;
  };
  return Math.round((at(to) - at(from)) / 86_400_000);
}

export interface Dated {
  /** What carries the date, in words: "picture tailscale-sign-in". */
  readonly what: string;
  readonly checkedOn: string;
}

/** One line for each date that is too old, or that lies after today (a typo), naming what to check again. */
export function staleDates(items: readonly Dated[], clock: Clock, maxDays = MAX_AGE_DAYS): string[] {
  const today = clock.today();
  const out: string[] = [];
  for (const item of items) {
    const age = daysBetween(item.checkedOn, today);
    if (age > maxDays) out.push(item.what + " was checked on " + item.checkedOn + ", " + age + " days ago (more than " + maxDays + "): check it against the live screen and its docs, then change the date");
    else if (age < 0) out.push(item.what + " says it was checked on " + item.checkedOn + ", after today (" + today + ")");
  }
  return out;
}
