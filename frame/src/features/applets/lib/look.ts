import type { AppletLook, SpaceIconView } from "$shared/ipc/bindings";

/** What stands for an applet in the sidebar. */
export type AppletMark =
  | { kind: "chosen"; icon: SpaceIconView; color: number }
  | { kind: "own"; src: string }
  | { kind: "letter"; text: string; color: number };

/** Only an image the applet host made from a PNG or an SVG: never markup. */
const IMAGE_URL = /^data:image\/(?:png|svg\+xml);base64,[A-Za-z0-9+/]+={0,2}$/;

/** Whether `src` is an icon the chrome may put in an image. */
export const isIconUrl = (src: string | null | undefined): src is string =>
  typeof src === "string" && IMAGE_URL.test(src);

/**
 * The mark of an applet, in this order: the one the person picked for it
 * on this Mac; else the applet's own icon; else its first letter, in the
 * hue the person picked or none.
 */
export function markOf(
  name: string,
  look: AppletLook | null | undefined,
  own: string | null,
  first: (text: string) => string,
): AppletMark {
  if (look?.icon) return { kind: "chosen", icon: look.icon, color: look.color };
  if (isIconUrl(own)) return { kind: "own", src: own };
  return { kind: "letter", text: first(name).toUpperCase(), color: look?.color ?? 0 };
}

/**
 * What the picker sends: no mark in the first hue is no choice at all, so
 * the applet's own icon shows again.
 */
export const lookOf = (icon: SpaceIconView | null, color: number): AppletLook | null =>
  icon === null && color === 0 ? null : { icon, color };
