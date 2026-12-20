/** The wordmark's letters as one path, in the coordinates of its own file
 *  (`public/zephium-wordmark.svg`), so the page can cut them out of its
 *  ground and fill them from one vector drawn in the same pass. The name is
 *  "ro", in lower case: two plain strokes of one weight, centred in a wide
 *  box so it sits where a longer name would and never grows taller. */
export const WORDMARK = {
  /** The file's view box. */
  x: 0,
  y: 8,
  width: 585,
  height: 84,
  /** The scale the file draws its letters at. */
  scaleX: 1,
  scaleY: 1,
  d: "M217.5 10H228.5V20.1A36 36 0 0 1 253.5 10H264.5V21H253.5A25 25 0 0 0 228.5 46V90H217.5Z M367.5 50A40 40 0 1 1 287.5 50A40 40 0 1 1 367.5 50Z M356.5 50A29 29 0 1 0 298.5 50A29 29 0 1 0 356.5 50Z",
} as const;
