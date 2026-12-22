import { expect, test } from "vitest";
import { pictureIn, readPicture } from "../lib/picture";

/** A picture drawn here, in the type asked for. */
async function drawn(type: string, width = 40, height = 20): Promise<File> {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d")!;
  context.fillStyle = "#0a6";
  context.fillRect(0, 0, width, height);
  const blob = await new Promise<Blob>((done) => canvas.toBlob((made) => done(made!), type));
  return new File([blob], "picture", { type: blob.type });
}

test("a small PNG is kept as it is", async () => {
  const file = await drawn("image/png");
  const read = await readPicture(file);
  expect(read).toEqual({ ok: true, png: file, width: 40, height: 20 });
});

test("a JPEG is made a PNG, for the clipboard", async () => {
  const file = await drawn("image/jpeg");
  expect(file.type).toBe("image/jpeg");
  const read = await readPicture(file);
  if (!read.ok) throw new Error(read.reason);
  expect(read.png.type).toBe("image/png");
  expect([read.width, read.height]).toEqual([40, 20]);
});

test("a picture that cannot fit GitHub's limit says so", async () => {
  expect(await readPicture(await drawn("image/png"), 10)).toEqual({ ok: false, reason: "tooBig" });
});

test("what is not a picture is unreadable", async () => {
  // (name, file)
  const cases: [string, File][] = [
    ["text", new File(["hello"], "a.txt", { type: "text/plain" })],
    ["broken bytes named a PNG", new File(["hello"], "a.png", { type: "image/png" })],
  ];
  for (const [name, file] of cases)
    expect(await readPicture(file), name).toEqual({ ok: false, reason: "unreadable" });
});

test("a paste or a drop gives its picture, and nothing else", async () => {
  const picture = new DataTransfer();
  const file = await drawn("image/png");
  picture.items.add(file);
  expect(pictureIn(picture)?.type).toBe("image/png");
  const text = new DataTransfer();
  text.setData("text/plain", "words");
  expect(pictureIn(text)).toBeNull();
  expect(pictureIn(null)).toBeNull();
});
