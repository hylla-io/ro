import { SvelteMap } from "svelte/reactivity";
import type { FaviconEntry, IconRef } from "$shared/ipc/bindings";
import { events } from "$shared/ipc/native-events";
import { createLifecycle, listenAll, type Unlisten } from "$shared/lib/lifecycle";
import { decode, pageOrigin, toneOf, type IconTone } from "$domain/site-icons";

export type { IconTone } from "$domain/site-icons";

// Native tracks which rasters this surface holds and sends only what it has
// not delivered, and it never learns of an eviction here. Raster keys here are
// content-addressed, so a surface never drops an icon on a profile change;
// twice native's own bound of 512 keeps every icon it still believes
// delivered, since at most that many rasters can come and go meanwhile.
const CAPACITY = 1024;

type Entry = { image: ImageData; tone: IconTone };

/** Keyed by origin and revision. A revision names exact pixels, so profiles
 *  holding different icons for one site never collide, and a profile that
 *  comes back finds what native will not resend. */
const rasters = new SvelteMap<string, Entry>();
/** The raster each profile last received for a site, for addresses that carry
 *  no reference of their own. Lookups use the profile the surface is showing. */
const sites = new SvelteMap<string, string>();
let owner = $state<string | null>(null);
const lifecycle = createLifecycle();
let initializing: Promise<void> | null = null;
let unlisten: Unlisten | null = null;

const refKey = (origin: string, revision: string) => `${origin}\u0000${revision}`;
const siteKey = (profile: string, origin: string) => `${profile}\u0000${origin}`;

function trim(map: SvelteMap<string, unknown>) {
  while (map.size > CAPACITY) {
    const oldest = map.keys().next();
    if (oldest.done) break;
    map.delete(oldest.value);
  }
}

function accept(profile: string, entries: readonly FaviconEntry[]) {
  owner = profile;
  for (const entry of entries) {
    const key = refKey(entry.origin, entry.revision);
    const held = rasters.get(key);
    const image = held ? held.image : decode(entry.rgba);
    if (!image) continue;
    rasters.delete(key);
    rasters.set(key, held ?? { image, tone: toneOf(image) });
    sites.delete(siteKey(profile, entry.origin));
    sites.set(siteKey(profile, entry.origin), key);
  }
  trim(rasters);
  trim(sites);
}

/** The pixels behind a projected reference, or null until they arrive. */
export function image(ref: IconRef | null | undefined): ImageData | null {
  if (!ref) return null;
  return rasters.get(refKey(ref.origin, ref.revision))?.image ?? null;
}

/** Whatever raster the shown profile already holds for a page's site, at any
 *  revision. For a stored address with no live reference of its own, such as a
 *  task's linked page; it asks native for nothing, so it may be null. */
export function forPage(url: string): { image: ImageData; tone: IconTone } | null {
  const origin = pageOrigin(url);
  if (origin === null || owner === null) return null;
  const key = sites.get(siteKey(owner, origin));
  const entry = key === undefined ? undefined : rasters.get(key);
  return entry ? { image: entry.image, tone: entry.tone } : null;
}

/** A listed address's mark: the reference native sent with the listing, else
 *  whatever has arrived for its site since. Native fetches what a listing
 *  lacks, so a row fills in without being listed again. */
export function mark(
  ref: IconRef | null | undefined,
  url: string | null | undefined,
): { image: ImageData; tone: IconTone } | null {
  const held = image(ref);
  if (held) return { image: held, tone: tone(ref) };
  return url ? forPage(url) : null;
}

export function tone(ref: IconRef | null | undefined): IconTone {
  if (!ref) return "mid";
  return rasters.get(refKey(ref.origin, ref.revision))?.tone ?? "mid";
}

export function init(): Promise<void> {
  if (initializing) return initializing;
  const generation = lifecycle.begin();
  initializing = listenAll([
    events.favicons.listen((event) => {
      if (lifecycle.isCurrent(generation)) {
        accept(event.payload.profile_id, event.payload.entries);
      }
    }),
  ])
    .then((listeners) => {
      if (!lifecycle.isCurrent(generation)) {
        for (const stop of listeners) stop();
        return;
      }
      unlisten = () => {
        for (const stop of listeners) stop();
      };
    })
    .catch((error: unknown) => {
      initializing = null;
      throw error;
    });
  return initializing;
}

export function dispose() {
  lifecycle.end();
  initializing = null;
  unlisten?.();
  unlisten = null;
  owner = null;
  rasters.clear();
  sites.clear();
}
