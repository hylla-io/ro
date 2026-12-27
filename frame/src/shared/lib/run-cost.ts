import * as m from "$shared/i18n/messages";
import type { RunCost } from "$shared/ipc/bindings";
import { formatLocale } from "$shared/lib/format-locale";

/* Money and times of work done on another computer. Settings shows them without the sentences of
 * $domain/agent-runs, so it does not load those. */

const MICRO = 1_000_000;
const CENT = MICRO / 100;
const dollars = (value: number) =>
  new Intl.NumberFormat(formatLocale(), { style: "currency", currency: "USD" }).format(value);

/** An amount in US dollars. Less than a cent is said as that, never as nothing. */
export function moneyText(microUsd: number | null): string {
  const value = microUsd ?? 0;
  if (value > 0 && value < CENT) return m.agent_run_cost_small({ amount: dollars(0.01) });
  return dollars(value / MICRO);
}

/** What a run cost, or how much is set aside while it is not over. */
export function costText(cost: RunCost, name: string): string {
  switch (cost.kind) {
    case "unknown":
      return m.agent_run_cost_unknown();
    case "set_aside":
      return m.agent_run_cost_aside({ amount: moneyText(cost.micro_usd) });
    case "counted":
      return m.agent_run_cost({ amount: moneyText(cost.micro_usd), name });
    case "all":
      return m.agent_run_cost_all({ amount: moneyText(cost.micro_usd) });
  }
}

/** A time as a person reads it: the hour alone when it is today. */
export function whenText(at: number | null, now = Date.now()): string {
  if (at === null) return "";
  const today = new Date(at).toDateString() === new Date(now).toDateString();
  return new Intl.DateTimeFormat(formatLocale(), {
    ...(today ? {} : { month: "short", day: "numeric" }),
    hour: "numeric",
    minute: "2-digit",
  }).format(at);
}
