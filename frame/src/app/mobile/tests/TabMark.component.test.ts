import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import "../mobile.css";
import * as pageIcons from "../icons.svelte";
import TabMark from "../components/TabMark.svelte";

// A tab's mark in WebKit: its site's icon as fixed pixels once the page has
// given it, its letter until then, and never a site's icon for a private tab.

function raster(red: number, green: number, blue: number): string {
  let binary = "";
  for (let at = 0; at < 32 * 32; at += 1) binary += String.fromCharCode(red, green, blue, 255);
  return btoa(binary);
}

afterEach(() => pageIcons.clear());

test("a site with no icon yet is marked by its letter", async () => {
  const screen = await render(TabMark, {
    item: { title: "Example", url: "https://example.com/page" },
  });
  const mark = screen.container.querySelector(".mark")!;
  expect(mark.textContent?.trim()).toBe("E");
  expect(mark.querySelector("canvas")).toBeNull();
  expect(mark.getAttribute("aria-hidden")).toBe("true");
});

test("the site's icon is painted from its pixels once the page gave it", async () => {
  pageIcons.take([{ origin: "https://example.com", revision: "r1", rgba: raster(200, 40, 40) }]);
  const screen = await render(TabMark, {
    item: { title: "Example", url: "https://example.com/other?q=1" },
  });
  const canvas = screen.container.querySelector<HTMLCanvasElement>(".mark canvas");
  expect(canvas).not.toBeNull();
  await expect.poll(() => canvas!.getContext("2d")!.getImageData(16, 16, 1, 1).data[0]).toBe(200);
  expect(screen.container.querySelector(".mark")!.textContent?.trim()).toBe("");
});

test("another site, a malformed raster or a private tab never shows the icon", async () => {
  pageIcons.take([
    { origin: "https://example.com", revision: "r1", rgba: raster(200, 40, 40) },
    { origin: "https://broken.example", revision: "r1", rgba: "not pixels" },
    { origin: "https://example.com/path", revision: "r2", rgba: raster(1, 2, 3) },
  ]);
  expect(pageIcons.forPage("https://broken.example/")).toBeNull();
  expect(pageIcons.forPage("https://other.example/")).toBeNull();
  const screen = await render(TabMark, {
    item: { title: "Example", url: "https://example.com/" },
    isPrivate: true,
  });
  const mark = screen.container.querySelector(".mark")!;
  expect(mark.getAttribute("data-private")).toBe("true");
  expect(mark.querySelector("canvas")).toBeNull();
  expect(mark.querySelector("svg")).not.toBeNull();
});
