import * as m from "$shared/i18n/messages";
import type { ShownName } from "$shared/ipc/bindings";

/*
 * The one place that turns a device's or a key set's name into words. A name
 * this computer did not give is another's claim, and is always said as one.
 * Nothing else reads `raw`: `tests/shown-name.test.ts` holds every source
 * file to that.
 */

type Name = ShownName | null | undefined;

/** A device's name inside a sentence, a question or a button's name:
 *  `my-air`, or `“my-air” (calls itself so)`; `unnamed` when it has none. */
export function deviceName(name: Name, unnamed: string): string {
  if (!name?.raw) return unnamed;
  return name.vouched ? name.raw : m.agent_work_claimed_name({ name: name.raw });
}

/** A device's name as the title of its own row: `calls itself “my-air”`. */
export function deviceTitle(name: Name, unnamed: string): string {
  if (!name?.raw) return unnamed;
  return name.vouched ? name.raw : m.sync_calls_itself({ name: name.raw });
}

/** A key set's name: `Work`, or `“Work” (named on another computer)`. */
export function setName(name: Name): string {
  if (!name?.raw) return m.key_sets_removed_unnamed();
  return name.vouched ? name.raw : m.key_sets_claimed_name({ name: name.raw });
}

/** The bare name, to compare or to put in a field for editing; never to show. */
export function bareName(name: Name): string {
  return name?.raw ?? "";
}
