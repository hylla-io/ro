import type { SyncCodeRefusal } from "$shared/ipc/bindings";
import * as m from "$shared/i18n/messages";
import { formatLocale } from "$shared/lib/format-locale";

/** A day and month, with the year only when it is not this year. */
export function dayIn(seconds: number): string {
  const date = new Date(seconds * 1000);
  const withYear = date.getFullYear() !== new Date().getFullYear();
  return new Intl.DateTimeFormat(formatLocale(), {
    day: "numeric",
    month: "long",
    ...(withYear ? { year: "numeric" } : {}),
  }).format(date);
}

const refusals: Record<SyncCodeRefusal, () => string> = {
  character: m.sync_recovery_refusal_character,
  length: m.sync_recovery_refusal_length,
  slip: m.sync_recovery_refusal_slip,
  wrong: m.sync_recovery_refusal_wrong,
  replaced: m.sync_recovery_refusal_replaced,
  already_first: m.sync_recovery_refusal_already_first,
  not_first: m.sync_recovery_refusal_not_first,
  full: m.sync_recovery_refusal_full,
  no_group: m.sync_recovery_refusal_no_group,
  sync_off: m.sync_join_refusal_sync_off_here,
  not_here: m.sync_recovery_refusal_not_here,
};

/** Why a typed recovery code does nothing, on a computer that is not first. */
export const refusalWords = (reason: SyncCodeRefusal): string => refusals[reason]();

/** The same on the first computer, which made every code itself: there is
 *  no newer one for it to hear of. */
export const refusalWordsOnFirst = (reason: SyncCodeRefusal): string =>
  reason === "wrong" ? m.sync_recovery_refusal_wrong_here() : refusals[reason]();
