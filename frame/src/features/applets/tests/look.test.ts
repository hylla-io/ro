import { expect, test } from "vitest";
import { isIconUrl, lookOf, markOf } from "../lib/look";

const first = (text: string) => text.charAt(0);
const png = "data:image/png;base64,iVBORw0KGgo=";
const svg = "data:image/svg+xml;base64,PHN2Zy8+";

test.each([
  {
    what: "the picked mark comes first",
    look: { icon: { kind: "symbol" as const, index: 3 }, color: 2 },
    own: png,
    want: { kind: "chosen", icon: { kind: "symbol", index: 3 }, color: 2 },
  },
  {
    what: "a picked emoji too",
    look: { icon: { kind: "emoji" as const, text: "🚀" }, color: 0 },
    own: null,
    want: { kind: "chosen", icon: { kind: "emoji", text: "🚀" }, color: 0 },
  },
  { what: "else the applet's own icon", look: null, own: svg, want: { kind: "own", src: svg } },
  {
    what: "a hue alone keeps the own icon",
    look: { icon: null, color: 4 },
    own: png,
    want: { kind: "own", src: png },
  },
  {
    what: "else the first letter",
    look: undefined,
    own: null,
    want: { kind: "letter", text: "L", color: 0 },
  },
  {
    what: "in the picked hue",
    look: { icon: null, color: 5 },
    own: null,
    want: { kind: "letter", text: "L", color: 5 },
  },
  {
    what: "an icon that is not a PNG or SVG image is no icon",
    look: null,
    own: "data:text/html;base64,PGI+",
    want: { kind: "letter", text: "L", color: 0 },
  },
])("$what", ({ look, own, want }) => {
  expect(markOf("lara", look, own, first)).toEqual(want);
});

test("only a base64 PNG or SVG data URL may go in an image", () => {
  expect(isIconUrl(png)).toBe(true);
  expect(isIconUrl(svg)).toBe(true);
  for (const src of [
    null,
    undefined,
    "",
    "applet://lara/icon.png",
    "https://example.com/icon.png",
    "data:image/svg+xml,<svg onload=alert(1)>",
    "data:image/jpeg;base64,AAAA",
    'data:image/png;base64,AA"onerror="x',
  ]) {
    expect(isIconUrl(src), String(src)).toBe(false);
  }
});

test("no mark in the first hue is no choice, so the own icon shows again", () => {
  expect(lookOf(null, 0)).toBeNull();
  expect(lookOf(null, 3)).toEqual({ icon: null, color: 3 });
  expect(lookOf({ kind: "symbol", index: 0 }, 0)).toEqual({
    icon: { kind: "symbol", index: 0 },
    color: 0,
  });
});
