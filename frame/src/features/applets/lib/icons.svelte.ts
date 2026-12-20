import { commands, type AppletSummary } from "$shared/ipc/bindings";
import { isIconUrl } from "./look";

/*
 * Each applet's own icon, as native read it from the applet's copy on this
 * Mac. The list names the icon by a key that changes only when a sync puts
 * a copy with another icon in place, so the bytes are asked for once per
 * icon, never on each read of the list. The chrome never loads applet://.
 */

type Own = { key: string; src: string | null };

let own = $state.raw<Record<string, Own>>({});
/** The icons being asked for, by applet and key. */
let asking: Record<string, true> = {};
/** The icon key of each applet in the last list read. */
let listed: Record<string, string> = {};
let generation = 0;

/** Applet `name`'s own icon as an image URL, or null. */
export const ownIcon = (name: string): string | null => own[name]?.src ?? null;

/** Follows the applets of the list: asks for an icon that is new or changed. */
export async function follow(list: readonly AppletSummary[]): Promise<void> {
  const at = generation;
  const kept: Record<string, Own> = {};
  const wanted: { name: string; key: string }[] = [];
  listed = {};
  for (const applet of list) {
    const key = applet.icon_key ?? null;
    if (key === null) continue;
    listed[applet.name] = key;
    const had = own[applet.name];
    // A changed icon shows the old one until the new one comes.
    if (had) kept[applet.name] = had;
    if (had?.key !== key) wanted.push({ name: applet.name, key });
  }
  own = kept;
  await Promise.all(wanted.map(({ name, key }) => ask(name, key, at)));
}

async function ask(name: string, key: string, at: number): Promise<void> {
  const id = `${name}\n${key}`;
  if (asking[id]) return;
  asking = { ...asking, [id]: true };
  const answer = await commands.appletIcon(name).catch(() => null);
  const { [id]: _done, ...rest } = asking;
  asking = rest;
  const src = isIconUrl(answer) ? answer : null;
  // A list read since may have dropped the applet, or named another icon.
  if (at !== generation || listed[name] !== key) return;
  own = { ...own, [name]: { key, src } };
}

/** Forgets every icon: for a chrome that starts again, and tests. */
export function reset(): void {
  generation += 1;
  own = {};
  asking = {};
  listed = {};
}
