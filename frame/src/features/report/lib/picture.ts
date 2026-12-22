/*
 * The picture a person adds to a report. It stays in this window's memory:
 * ro writes it nowhere, and sends it nowhere. GitHub has no way to take a
 * picture from an address, so ro copies it to the clipboard when the person
 * opens GitHub, and the person pastes it there. The clipboard takes PNG, and
 * GitHub takes a picture up to 10 MB, so the picture is made a PNG that fits.
 */

/** The largest picture GitHub takes in an issue. */
const PICTURE_BYTES = 10 * 1024 * 1024;

/** The longest side kept. A screenshot of any Apple screen today fits whole. */
export const PICTURE_SIDE = 5120;

/** How much each try shrinks a PNG that is still too big. */
const SHRINK = 0.7;
const TRIES = 4;

export type PictureResult =
  | { ok: true; png: Blob; width: number; height: number }
  | { ok: false; reason: "unreadable" | "tooBig" };

/** The size a picture is drawn at: its own, or scaled down so its longest
 *  side is `side`, keeping its shape. Never zero, never scaled up. */
export function fitSide(
  width: number,
  height: number,
  side = PICTURE_SIDE,
): { width: number; height: number } {
  const longest = Math.max(width, height);
  if (longest <= side) return { width: Math.max(1, width), height: Math.max(1, height) };
  const scale = side / longest;
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
}

/** The image file a paste or a drop holds, if any. */
export function pictureIn(data: DataTransfer | null): File | null {
  if (!data) return null;
  for (const file of Array.from(data.files)) if (file.type.startsWith("image/")) return file;
  for (const item of Array.from(data.items ?? []))
    if (item.kind === "file" && item.type.startsWith("image/")) return item.getAsFile();
  return null;
}

function encode(bitmap: ImageBitmap, width: number, height: number): Promise<Blob | null> {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d");
  if (!context) return Promise.resolve(null);
  context.drawImage(bitmap, 0, 0, width, height);
  return new Promise((done) => canvas.toBlob(done, "image/png"));
}

/**
 * The picture as a PNG GitHub takes. A PNG already small enough is kept
 * as it is; anything else is drawn again, smaller each try, until it fits.
 */
export async function readPicture(file: Blob, limit = PICTURE_BYTES): Promise<PictureResult> {
  if (!file.type.startsWith("image/")) return { ok: false, reason: "unreadable" };
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    return { ok: false, reason: "unreadable" };
  }
  try {
    let { width, height } = fitSide(bitmap.width, bitmap.height);
    const whole = width === bitmap.width && height === bitmap.height;
    if (whole && file.type === "image/png" && file.size <= limit)
      return { ok: true, png: file, width, height };
    for (let attempt = 0; attempt < TRIES; attempt += 1) {
      const png = await encode(bitmap, width, height);
      if (!png) return { ok: false, reason: "unreadable" };
      if (png.size <= limit) return { ok: true, png, width, height };
      ({ width, height } = fitSide(width, height, Math.floor(Math.max(width, height) * SHRINK)));
    }
    return { ok: false, reason: "tooBig" };
  } finally {
    bitmap.close();
  }
}
