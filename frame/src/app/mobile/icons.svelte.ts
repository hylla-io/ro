import { SvelteMap } from "svelte/reactivity";
import { decode, pageOrigin, toneOf, type IconTone } from "$domain/site-icons";
import type { PageIcon } from "./ipc";

/*
 * Site icons on iPhone and iPad, by origin. Native has each page decode its
 * own icon into the fixed 32x32 raster, keeps up to 200 and sends each once;
 * the chrome paints the pixels and never loads a page's image. A site with
 * no icon yet is marked by its letter.
 */

/** Native keeps 200; room for them all and some it sent before an eviction. */
const CAPACITY = 400;

type Held = { revision: string; image: ImageData; tone: IconTone };

const held = new SvelteMap<string, Held>();

/** Takes the icons native sent; a malformed raster is dropped. */
export function take(icons: readonly PageIcon[]): void {
  for (const icon of icons) {
    if (pageOrigin(icon.origin) !== icon.origin) continue;
    const known = held.get(icon.origin);
    if (known?.revision === icon.revision) continue;
    const image = decode(icon.rgba);
    if (!image) continue;
    held.delete(icon.origin);
    held.set(icon.origin, { revision: icon.revision, image, tone: toneOf(image) });
  }
  while (held.size > CAPACITY) {
    const oldest = held.keys().next();
    if (oldest.done) break;
    held.delete(oldest.value);
  }
}

/** The icon of a page's site, when this device holds one. */
export function forPage(url: string): { image: ImageData; tone: IconTone } | null {
  const origin = pageOrigin(url);
  const found = origin === null ? undefined : held.get(origin);
  return found ? { image: found.image, tone: found.tone } : null;
}

/** Forgets every icon, as the chrome closing does. */
export function clear(): void {
  held.clear();
}
