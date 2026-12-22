/*
 * The two things a report copies: the picture, and the words when they are
 * too long for a link. Each is copied only on the person's press, and each
 * call must start inside that press: WebKit refuses a clipboard write that
 * comes after the gesture has ended.
 */

/** Copies a PNG; false when the system refused. */
export async function copyPicture(png: Blob): Promise<boolean> {
  try {
    await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
    return true;
  } catch {
    return false;
  }
}

/** Copies plain text; false when the system refused. */
export async function copyWords(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
