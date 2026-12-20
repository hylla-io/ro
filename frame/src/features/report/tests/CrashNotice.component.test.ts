import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import * as request from "../lib/request.svelte";
import { checkCrash } from "../lib/crash";
import CrashNotice from "../components/CrashNotice.svelte";

const native = vi.hoisted(() => ({ crashed: vi.fn(async () => false) }));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({ reportCrashNotice: native.crashed });
});

afterEach(() => {
  request.dismissCrashNotice();
  request.close();
  native.crashed.mockReset();
  native.crashed.mockResolvedValue(false);
});

const notice = () => page.getByRole("group", { name: "ro quit unexpectedly last time." });

test("no crash, no notice", async () => {
  await render(CrashNotice);
  await checkCrash();
  expect(native.crashed).toHaveBeenCalledOnce();
  await expect.element(notice()).not.toBeInTheDocument();
});

test("after a crash, one calm notice offers a report", async () => {
  native.crashed.mockResolvedValue(true);
  await render(CrashNotice);
  await checkCrash();
  await expect.element(notice()).toBeVisible();
  // Not a modal: nothing else is held back while it shows.
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
  await page.getByRole("button", { name: "Report…" }).click();
  await expect.element(notice()).not.toBeInTheDocument();
  expect(request.pending()).toBe("fault");
});

test("Dismiss keeps nothing and opens nothing", async () => {
  native.crashed.mockResolvedValue(true);
  await render(CrashNotice);
  await checkCrash();
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect.element(notice()).not.toBeInTheDocument();
  expect(request.pending()).toBeNull();
  expect(request.crashNotice()).toBe(false);
});

test("a failed ask shows nothing", async () => {
  native.crashed.mockRejectedValue(new Error("gone"));
  await render(CrashNotice);
  await checkCrash();
  await expect.element(notice()).not.toBeInTheDocument();
});
