import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { AppletSummary } from "$shared/ipc/bindings";
import * as icons from "../lib/icons.svelte";

const native = vi.hoisted(() => ({
  icon: vi.fn(async (_name: string): Promise<string | null> => null),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({ appletIcon: native.icon });
});

const PNG = "data:image/png;base64,iVBORw0KGgo=";
const SVG = "data:image/svg+xml;base64,PHN2Zy8+";

const applet = (name: string, icon_key?: string | null): AppletSummary => ({
  name,
  server: `${name}.tail.ts.net`,
  last_sync_at: null,
  last_error: null,
  pending_entries: 0,
  pending_blobs: 0,
  syncing: false,
  ready: true,
  icon_key,
});

beforeEach(() => {
  icons.reset();
  native.icon.mockReset();
});

afterEach(() => icons.reset());

test("an icon is asked for once per key, again only when a sync changes it", async () => {
  native.icon.mockResolvedValue(PNG);
  await icons.follow([applet("lara", "a1"), applet("notes")]);
  expect(native.icon.mock.calls).toEqual([["lara"]]);
  expect(icons.ownIcon("lara")).toBe(PNG);
  expect(icons.ownIcon("notes")).toBeNull();

  await icons.follow([applet("lara", "a1"), applet("notes")]);
  expect(native.icon).toHaveBeenCalledTimes(1);

  native.icon.mockResolvedValue(SVG);
  const changing = icons.follow([applet("lara", "b2")]);
  // The old icon shows until the new one comes.
  expect(icons.ownIcon("lara")).toBe(PNG);
  await changing;
  expect(native.icon).toHaveBeenCalledTimes(2);
  expect(icons.ownIcon("lara")).toBe(SVG);
});

test("an applet that leaves the list, or its icon, takes its icon along", async () => {
  native.icon.mockResolvedValue(PNG);
  await icons.follow([applet("lara", "a1")]);
  await icons.follow([applet("lara", null)]);
  expect(icons.ownIcon("lara")).toBeNull();
  await icons.follow([applet("lara", "a1")]);
  await icons.follow([]);
  expect(icons.ownIcon("lara")).toBeNull();
});

test("an answer for a list read since, or anything but an image URL, is dropped", async () => {
  let reply!: (value: string | null) => void;
  native.icon.mockReturnValueOnce(new Promise((resolve) => (reply = resolve)));
  const first = icons.follow([applet("lara", "a1")]);
  await icons.follow([]);
  reply(PNG);
  await first;
  expect(icons.ownIcon("lara")).toBeNull();

  native.icon.mockResolvedValueOnce("data:text/html;base64,PGI+");
  await icons.follow([applet("lara", "a1")]);
  expect(icons.ownIcon("lara")).toBeNull();

  native.icon.mockRejectedValueOnce(new Error("gone"));
  await icons.follow([applet("lara", "a2")]);
  expect(icons.ownIcon("lara")).toBeNull();
});
