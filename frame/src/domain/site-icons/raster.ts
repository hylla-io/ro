/*
 * A site's icon as privileged chrome receives it: one fixed 32x32 RGBA
 * raster, base64, which a page renderer decoded. Shared by the desktop's
 * favicon store and the iPhone and iPad chrome; it holds no transport.
 */

const SIDE = 32;
const BYTE_LENGTH = SIDE * SIDE * 4;
const BASE64_LENGTH = Math.ceil(BYTE_LENGTH / 3) * 4;

/** How a mark sits against a surface. A near-neutral icon the colour of the
 *  chrome behind it reads as an empty square; a coloured one never does,
 *  however dark it is, which is why chroma decides alongside luminance. */
export type IconTone = "dark" | "light" | "mid";

const DARK_LUMINANCE = 70;
const LIGHT_LUMINANCE = 200;
const NEUTRAL_CHROMA = 40;
/** The share of the raster an icon must cover to count as a tile: a filled
 *  shape that brings its own ground, as an app icon does. A plate behind a
 *  tile only shows as a rim around it. */
const TILE_COVERAGE = 0.6;

/** Site renderers decode page-controlled image formats. This surface accepts
 *  one fixed-size RGBA buffer and paints it directly. */
export function decode(encoded: string): ImageData | null {
  if (encoded.length !== BASE64_LENGTH || typeof ImageData === "undefined") return null;
  try {
    const binary = atob(encoded);
    if (binary.length !== BYTE_LENGTH) return null;
    const bytes = new Uint8ClampedArray(BYTE_LENGTH);
    for (let index = 0; index < BYTE_LENGTH; index += 1) bytes[index] = binary.charCodeAt(index);
    return new ImageData(bytes, SIDE, SIDE);
  } catch {
    return null;
  }
}

/** Measured over the opaque pixels only, so a small mark on a transparent
 *  field is judged by the mark rather than by the empty space around it. A
 *  tile is never plated, whatever its colour. */
export function toneOf(image: ImageData): IconTone {
  const pixels = image.data;
  let luminance = 0;
  let chroma = 0;
  let opaque = 0;
  for (let index = 0; index < pixels.length; index += 4) {
    if (pixels[index + 3]! < 32) continue;
    const red = pixels[index]!;
    const green = pixels[index + 1]!;
    const blue = pixels[index + 2]!;
    opaque += 1;
    luminance += 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    chroma += Math.max(red, green, blue) - Math.min(red, green, blue);
  }
  if (opaque === 0) return "mid";
  if (opaque >= SIDE * SIDE * TILE_COVERAGE) return "mid";
  const meanLuminance = luminance / opaque;
  const meanChroma = chroma / opaque;
  if (meanChroma >= NEUTRAL_CHROMA) return "mid";
  if (meanLuminance < DARK_LUMINANCE) return "dark";
  return meanLuminance > LIGHT_LUMINANCE ? "light" : "mid";
}

/** The origin a page's site is keyed by, as native names it: the URL
 *  parser's own serialization, so an IPv6 or international host reads the
 *  same on both sides. Null for anything that is not a web page. */
export function pageOrigin(url: string): string | null {
  try {
    const page = new URL(url);
    return page.protocol === "https:" || page.protocol === "http:" ? page.origin : null;
  } catch {
    return null;
  }
}
