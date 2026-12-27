import { claims, gave } from "$shared/lib/tests/names";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type {
  SyncCode,
  SyncCodeCopy,
  SyncCodeNew,
  SyncCodeNext,
  SyncCodeRefusal,
  SyncFirstCheck,
  SyncFirstDone,
  SyncFirstNext,
  SyncMovePlan,
  SyncOther,
  SyncSplitDone,
  SyncStanding,
  SyncStatus,
} from "$shared/ipc/bindings";
import * as notices from "$session/notice.svelte";
import SyncPage from "../components/sections/SyncPage.svelte";

const native = vi.hoisted(() => ({
  status: vi.fn<() => Promise<SyncStatus>>(),
  show: vi.fn<() => Promise<SyncCode>>(),
  saved: vi.fn<() => Promise<boolean>>(),
  copy: vi.fn<(next: string | null) => Promise<SyncCodeCopy>>(),
  choose: vi.fn<(typed: string) => Promise<SyncSplitDone>>(),
  codeNext: vi.fn<(typed: string | null) => Promise<SyncCodeNext>>(),
  renew: vi.fn<(typed: string | null, next: string) => Promise<SyncCodeNew>>(),
  forget: vi.fn<() => Promise<void>>(),
  check: vi.fn<(typed: string) => Promise<SyncFirstCheck>>(),
  next: vi.fn<(typed: string, keep: string[], shown: string[]) => Promise<SyncFirstNext>>(),
  confirm:
    vi.fn<
      (typed: string, keep: string[], shown: string[], next: string) => Promise<SyncFirstDone>
    >(),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    syncStatus: native.status,
    syncCodeShow: native.show,
    syncCodeSaved: native.saved,
    syncCodeCopy: native.copy,
    syncSplitChoose: native.choose,
    syncCodeNext: native.codeNext,
    syncCodeNew: native.renew,
    // A dialog may close after the mocks were reset.
    syncNextForget: async () => native.forget(),
    syncFirstCheck: native.check,
    syncFirstNext: native.next,
    syncFirstConfirm: native.confirm,
    syncRemoved: async () => [],
    syncRooms: async () => ({
      offered: false,
      keeper: null,
      on: false,
      pending: 0,
      reach: null,
      last_ok: null,
      own: [],
      claimed: false,
      claimed_by: null,
      pages_only_here: 0,
      phones: 0,
    }),
    agentWorkStatus: async () => ({ computers: [], failed: false, full: false }),
    agentRunsForOthers: async () => ({
      shows: false,
      known: false,
      state: "taking",
      computers: [],
    }),
    chromeModal: async () => {},
  });
});

// Made up; no key opens with it.
const GROUPS = Array.from({ length: 14 }, (_, at) => `K7Q${"ABCDEFGHJKMNPR"[at]}`);
const NEW_GROUPS = GROUPS.map((group) => group.replace("K7Q", "N3W"));
const TYPED = "k7qa k7qb";

const minutesAgo = (minutes: number) => Math.floor(Date.now() / 1000) - minutes * 60;

const other = (overrides: Partial<SyncOther> = {}): SyncOther => ({
  id: "o-laptop",
  name: gave("my-laptop"),
  kind: "mac",
  state: "awake",
  last_seen: minutesAgo(1),
  via: null,
  first: false,
  ...overrides,
});

/** The first computer of a group with one other computer. */
const status = (overrides: Partial<SyncStatus> = {}): SyncStatus => ({
  available: true,
  computer: { name: "my-mac", chosen: true, kind: "mac" },
  enabled: true,
  tailscale: "connected",
  mac_name: "my-mac.example.ts.net",
  devices: [],
  requests: [],
  suggested_name: "iPhone",
  full: false,
  careful_deletes: false,
  hosts: true,
  keeper: null,
  no_first: false,
  moved_by_older: false,
  looks_for_first: false,
  looks_long: false,
  first_answer: "settled",
  own_rooms: false,
  others: [other()],
  first: true,
  first_name: null,
  leaving: false,
  group_full: false,
  gone: [],
  clock_off_minutes: null,
  code_unsaved: false,
  may_be_first: false,
  out: null,
  split: null,
  ...overrides,
});

/** A Mac in the group of my-mac. */
const member = (overrides: Partial<SyncStatus> = {}) =>
  status({
    computer: { name: "my-laptop", chosen: true, kind: "mac" },
    first: false,
    first_name: gave("my-mac"),
    others: [other({ id: "o-mac", name: gave("my-mac"), first: true })],
    may_be_first: true,
    ...overrides,
  });

const standing = (id: string, overrides: Partial<SyncStanding> = {}): SyncStanding => ({
  id,
  name: gave(id),
  kind: "iphone",
  last_synced: minutesAgo(5),
  known_since: minutesAgo(60 * 24 * 30),
  new: false,
  same_name: false,
  local_only: false,
  ...overrides,
});

const plan = (overrides: Partial<SyncMovePlan> = {}): SyncMovePlan => ({
  devices: [
    standing("my-phone"),
    standing("my-pad", { name: claims("my-pad"), kind: "ipad", last_synced: null }),
  ],
  old_first: standing("my-mac", { kind: "mac" }),
  has_its_rooms: true,
  ...overrides,
});

beforeEach(() => {
  native.status.mockResolvedValue(status());
  native.show.mockResolvedValue({ kind: "code", groups: GROUPS });
  native.saved.mockResolvedValue(true);
  native.codeNext.mockResolvedValue({ kind: "code", id: "next-1", groups: NEW_GROUPS });
  native.renew.mockResolvedValue({ kind: "done" });
  native.forget.mockResolvedValue();
  native.check.mockResolvedValue({ kind: "ready", plan: plan() });
  native.next.mockResolvedValue({ kind: "code", id: "next-1", groups: NEW_GROUPS });
  native.confirm.mockResolvedValue({ kind: "done" });
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.resetAllMocks();
});

const NOTICE = "Save your recovery code";
const codeDialog = () => page.getByRole("dialog", { name: "Your recovery code" });
const moveDialog = () => page.getByRole("dialog", { name: "Make this the first computer" });
const showButton = () => page.getByRole("button", { name: "Show the code" });
const newButton = () => page.getByRole("button", { name: "Make a new code" });

async function openCode() {
  native.status.mockResolvedValue(status({ code_unsaved: true }));
  await render(SyncPage);
  await showButton().click();
}

async function typeCode() {
  native.status.mockResolvedValue(member());
  await render(SyncPage);
  await page.getByRole("button", { name: "Make this the first computer" }).click();
  await moveDialog().getByRole("textbox", { name: "Recovery code" }).fill(TYPED);
  await moveDialog().getByRole("button", { name: "Continue" }).click();
}

const continueButton = () => moveDialog().getByRole("button", { name: "Continue" });
const savedButton = () => moveDialog().getByRole("button", { name: "I saved it" });
const newDialog = () => page.getByRole("dialog", { name: "Make a new recovery code?" });
/** Nothing of a code to come is left in the page. */
const noNewCode = () => expect(document.documentElement.outerHTML).not.toMatch(/N3W|N 3 W/u);

test("the notice says why to save the code, and goes once it is saved", async () => {
  await openCode();
  await expect
    .element(page.getByRole("status").filter({ hasText: NOTICE }))
    .toMatchTextContent("With the code, any of your Macs can become the first computer.");
  await expect
    .element(codeDialog().getByText(/^This code is the owner of your group\./u))
    .toHaveFocus();
  native.status.mockResolvedValue(status());
  await codeDialog().getByRole("button", { name: "I saved it" }).click();
  expect(native.saved).toHaveBeenCalledTimes(1);
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  await expect.element(page.getByText(NOTICE)).not.toBeInTheDocument();
  // The button that opened it is gone: focus goes to the code's own row.
  await expect.element(newButton()).toHaveFocus();
});

test("a saved code shows no notice", async () => {
  await render(SyncPage);
  await expect.element(page.getByText("This computer does not hold the code.")).toBeVisible();
  await expect.element(page.getByText(NOTICE)).not.toBeInTheDocument();
});

test("the code is read group by group, one character at a time", async () => {
  await openCode();
  const list = codeDialog().getByRole("list", { name: "Recovery code" });
  await expect.element(list).toBeVisible();
  expect(list.getByRole("listitem").elements()).toHaveLength(14);
  await expect
    .element(list.getByRole("listitem", { name: "Group 1 of 14: K 7 Q A", exact: true }))
    .toHaveTextContent("K7QA");
  await expect
    .element(list.getByRole("listitem", { name: "Group 14 of 14: K 7 Q R", exact: true }))
    .toBeVisible();
  await expect
    .element(
      codeDialog().getByText(
        "This code is the owner of your group. With it, any of your Macs can become the first computer. This computer holds a copy until you press I saved it. If you lose the code, you can still press Start over.",
      ),
    )
    .toBeVisible();
});

test("Copy is ro's own, which stays on this Mac, and says when it goes", async () => {
  const writeText = vi.spyOn(navigator.clipboard, "writeText");
  native.copy.mockResolvedValueOnce({ kind: "copied", clears_in_secs: 120 });
  await openCode();
  await codeDialog().getByRole("button", { name: "Copy" }).click();
  await expect
    .element(codeDialog().getByRole("status"))
    .toHaveTextContent(
      "Copied, for this Mac only. ro clears it from the clipboard in 2 min., or copy something else to clear it sooner. If ro crashes or is forced to quit, it cannot clear it.",
    );
  expect(native.copy).toHaveBeenLastCalledWith(null);
  native.copy.mockResolvedValueOnce({ kind: "failed" });
  await codeDialog().getByRole("button", { name: "Copy" }).click();
  await expect
    .element(codeDialog().getByRole("status"))
    .toHaveTextContent("Copy did not work. Try again, or write the code down.");
  expect(writeText).not.toHaveBeenCalled();
});

test("what to do about a stolen first computer is a list, in the order that counts", async () => {
  const steps: [string, ...string[]] = [
    "Remove it, and every device you do not know, from your Tailscale network.",
    "Check that your other devices had this version of ro and listed each other before the theft. Link any other device again.",
    "Take the newest code you saved. If you never pressed I saved it, the stolen computer can still hold the code: use Start over.",
    "If anyone else saw one of your codes, a used one too, use Start over.",
    "Choose a Mac that was linked before the theft. Keep it on.",
    "Set the clock right on each device.",
    "Make that Mac the first computer with the code. Keep only devices you know, and save the new code.",
    "Open ro on each other device and leave it open. If it shows two first computers, type the new code there.",
    "Check that each device names the new Mac and is linked to it. If one is not after a day, unlink it and link it again.",
  ];
  const listed = (dialog: ReturnType<typeof codeDialog>) =>
    dialog
      .getByRole("list", { name: "If your first computer is stolen" })
      .getByRole("listitem")
      .elements()
      .map((item) => item.textContent.trim());
  await openCode();
  await expect.element(codeDialog().getByText(steps[0])).toBeVisible();
  expect(listed(codeDialog())).toEqual(steps);
  await userEvent.keyboard("{Escape}");
  // It stands where the code is typed too: Tailscale comes before the move.
  native.status.mockResolvedValue(member());
  await page.getByRole("button", { name: "Check again" }).click();
  await page.getByRole("button", { name: "Make this the first computer" }).click();
  await expect.element(moveDialog().getByText(steps[0])).toBeVisible();
  expect(listed(moveDialog())).toEqual(steps);
});

test("a copy ro could not delete keeps the dialog and says so", async () => {
  native.saved.mockResolvedValue(false);
  await openCode();
  await codeDialog().getByRole("button", { name: "I saved it" }).click();
  await expect
    .element(codeDialog().getByRole("alert"))
    .toHaveTextContent("ro could not delete its copy. Try again.");
  await expect.element(codeDialog().getByRole("list", { name: "Recovery code" })).toBeVisible();
});

test("Not now keeps the code unsaved, and the page holds none of it", async () => {
  native.status.mockResolvedValue(status({ code_unsaved: true }));
  await render(SyncPage);
  await expect.element(showButton()).toBeVisible();
  (showButton().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.element(codeDialog().getByText("K7QA")).toBeVisible();
  await codeDialog().getByRole("button", { name: "Not now" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.saved).not.toHaveBeenCalled();
  expect(document.documentElement.outerHTML).not.toMatch(/K7Q|K 7 Q/u);
  await expect.element(page.getByText(NOTICE)).toBeVisible();
  await expect.element(showButton()).toHaveFocus();
});

test("a code that comes after the dialog closed is dropped", async () => {
  let give = (_code: SyncCode) => {};
  native.show.mockReturnValueOnce(new Promise((done) => (give = done)));
  await openCode();
  await expect.element(codeDialog().getByText("Reading the code…")).toBeVisible();
  await userEvent.keyboard("{Escape}");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  give({ kind: "code", groups: GROUPS });
  // Opened again, it waits for its own answer.
  native.show.mockReturnValueOnce(new Promise(() => {}));
  await showButton().click();
  await expect.element(codeDialog().getByText("Reading the code…")).toBeVisible();
  expect(document.documentElement.outerHTML).not.toContain("K7Q");
});

test("no code here, and a Keychain that refuses, are said in words", async () => {
  native.show.mockResolvedValueOnce({ kind: "failed" });
  await openCode();
  await expect
    .element(codeDialog().getByRole("alert"))
    .toHaveTextContent("The Keychain did not give the code. Try again.");
  native.show.mockResolvedValueOnce({ kind: "none" });
  await codeDialog().getByRole("button", { name: "Try again" }).click();
  await expect
    .element(codeDialog().getByRole("alert"))
    .toHaveTextContent("This computer no longer holds the code.");
  await expect
    .element(codeDialog().getByRole("button", { name: "I saved it" }))
    .not.toBeInTheDocument();
  await codeDialog().getByRole("button", { name: "Done" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
});

test("a new code shows first, and counts only once it is saved", async () => {
  native.status.mockResolvedValue(status({ code_unsaved: true }));
  await render(SyncPage);
  await expect.element(page.getByText(/^This computer still holds the code/u)).toBeVisible();
  await newButton().click();
  await expect
    .element(newDialog())
    .toHaveAccessibleDescription(
      "The old code stops working on each computer once it hears of the new one. Make a new code if someone may have seen the old one.",
    );
  await expect.element(newDialog().getByRole("textbox")).not.toBeInTheDocument();
  await newDialog().getByRole("button", { name: "Continue" }).click();
  expect(native.codeNext).toHaveBeenCalledWith(null);
  await expect
    .element(newDialog().getByRole("heading", { name: "Save your new code" }))
    .toHaveFocus();
  await expect
    .element(
      newDialog().getByText(
        "This is your new code. It takes the place of the old one when you press I saved it. Until then your old code still works.",
      ),
    )
    .toBeVisible();
  await expect
    .element(newDialog().getByRole("listitem", { name: "Group 1 of 14: N 3 W A", exact: true }))
    .toBeVisible();
  native.copy.mockResolvedValueOnce({ kind: "copied", clears_in_secs: 120 });
  await newDialog().getByRole("button", { name: "Copy" }).click();
  expect(native.copy).toHaveBeenCalledWith("next-1");
  expect(native.renew).not.toHaveBeenCalled();
  // One that fails keeps the code, which was not made the group's.
  native.renew.mockResolvedValueOnce({ kind: "failed" });
  await newDialog().getByRole("button", { name: "I saved it" }).click();
  await expect
    .element(newDialog().getByRole("alert"))
    .toHaveTextContent("No new code was made. Your code still works. Try again.");
  native.status.mockResolvedValue(status());
  await newDialog().getByRole("button", { name: "I saved it" }).click();
  expect(native.renew.mock.calls).toEqual([
    [null, "next-1"],
    [null, "next-1"],
  ]);
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  await expect.element(newButton()).toHaveFocus();
  expect(native.forget).not.toHaveBeenCalled();
  noNewCode();
});

test("Cancel makes no new code, and none is left behind", async () => {
  native.status.mockResolvedValue(status({ code_unsaved: true }));
  await render(SyncPage);
  await newButton().click();
  await newDialog().getByRole("button", { name: "Continue" }).click();
  await expect.element(newDialog().getByText("N3WA")).toBeVisible();
  await newDialog().getByRole("button", { name: "Cancel" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.renew).not.toHaveBeenCalled();
  expect(native.forget).toHaveBeenCalledTimes(1);
  noNewCode();
  await expect.element(page.getByText(NOTICE)).toBeVisible();
});

test("a code ro no longer holds is asked for, and a refusal stands at the field", async () => {
  await render(SyncPage);
  await newButton().click();
  const field = newDialog().getByRole("textbox", { name: "Your current recovery code" });
  const go = newDialog().getByRole("button", { name: "Continue" });
  await expect.element(go).toBeDisabled();
  await field.fill(TYPED);
  native.codeNext.mockResolvedValueOnce({ kind: "refused", reason: "wrong" });
  await go.click();
  expect(native.codeNext).toHaveBeenCalledWith(TYPED);
  await expect
    .element(field)
    .toHaveAccessibleDescription("This is not your group’s code. Check it and try again.");
  await expect.element(field).toHaveFocus();
  native.codeNext.mockResolvedValueOnce({ kind: "failed" });
  await go.click();
  await expect
    .element(newDialog().getByRole("alert"))
    .toHaveTextContent("No new code was made. Your code still works. Try again.");
  // Refused only once it was saved: back to the field, and the code goes.
  await go.click();
  native.renew.mockResolvedValueOnce({ kind: "refused", reason: "replaced" });
  await newDialog().getByRole("button", { name: "I saved it" }).click();
  expect(native.renew).toHaveBeenCalledExactlyOnceWith(TYPED, "next-1");
  await expect.element(field).toHaveFocus();
  expect(native.forget).toHaveBeenCalledTimes(1);
  noNewCode();
});

test("a held code that is gone from the Keychain is asked for", async () => {
  native.status.mockResolvedValue(status({ code_unsaved: true }));
  native.codeNext.mockResolvedValueOnce({ kind: "refused", reason: "wrong" });
  await render(SyncPage);
  await newButton().click();
  await newDialog().getByRole("button", { name: "Continue" }).click();
  await expect
    .element(newDialog().getByRole("textbox"))
    .toHaveAccessibleDescription("This computer no longer holds the code. Type it here.");
});

test("only a computer that may become first offers it", async () => {
  native.status.mockResolvedValue(member({ may_be_first: false }));
  const screen = await render(SyncPage);
  await expect.element(page.getByRole("button", { name: "Start over" })).toBeVisible();
  const make = page.getByRole("button", { name: "Make this the first computer" });
  await expect.element(make).not.toBeInTheDocument();
  await expect.element(newButton()).not.toBeInTheDocument();
  await screen.unmount();
  native.status.mockResolvedValue(member());
  await render(SyncPage);
  await expect.element(make).toBeVisible();
  await expect
    .element(
      page.getByText(
        "Use it when your first computer is lost, or before you give it away. You need the recovery code.",
      ),
    )
    .toBeVisible();
  // Start over names the other way.
  await page.getByRole("button", { name: "Start over" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Start over?" }))
    .toHaveAccessibleDescription(/your recovery code is the other way/u);
});

test.each<[SyncCodeRefusal, string]>([
  ["character", "This has a letter or sign that is in no recovery code. Check it and try again."],
  ["length", "This is too short or too long. A recovery code has 56 letters and digits."],
  ["slip", "One letter or more is not right. Check it and try again."],
  [
    "wrong",
    "This is not your group’s code, as far as this computer knows. If you made a newer code, open ro on this computer while your first computer is on, then try again.",
  ],
  ["replaced", "A newer code was made since. If you did not make it, use Start over."],
  ["already_first", "This computer is the first computer already."],
  ["not_first", "Only the first computer makes a new code."],
  [
    "full",
    "Your group cannot change its first computer or its code any more. Press Start over to make a new group.",
  ],
  ["no_group", "This computer is in no group."],
  ["sync_off", "Sync is off on this computer. Turn it on, then try again."],
  ["not_here", "Only a Mac can be the first computer."],
])("a refused code (%s) says why at the field", async (reason, text) => {
  native.check.mockResolvedValue({ kind: "refused", reason });
  await typeCode();
  const field = moveDialog().getByRole("textbox", { name: "Recovery code" });
  await expect.element(moveDialog().getByRole("alert")).toHaveTextContent(text);
  await expect.element(field).toHaveAccessibleDescription(text);
  await expect.element(field).toHaveAttribute("aria-invalid", "true");
  await expect.element(field).toHaveFocus();
  await expect.element(field).toHaveValue(TYPED);
  // All of it can be read: nothing of the code is out of sight.
  const shown = field.element() as HTMLTextAreaElement;
  expect(shown.scrollHeight).toBeLessThanOrEqual(shown.clientHeight);
  // Typing again takes the reason away.
  await field.fill("k7qc");
  await expect
    .element(field)
    .toHaveAccessibleDescription("Spaces, dashes and small letters are fine.");
});

test("no device stays without a click, and Cancel signs nothing", async () => {
  await typeCode();
  expect(native.check).toHaveBeenCalledWith(TYPED);
  await expect
    .element(moveDialog().getByRole("heading", { name: /These devices stay in your group/u }))
    .toHaveFocus();
  const phone = moveDialog().getByRole("checkbox", { name: "my-phone" });
  const pad = moveDialog().getByRole("checkbox", { name: "calls itself “my-pad”" });
  await expect.element(phone).not.toBeChecked();
  await expect.element(pad).not.toBeChecked();
  await expect
    .element(phone)
    .toHaveAccessibleDescription(
      expect.stringMatching(/^iPhone · Known here since .+ · Last synced 5 minutes ago$/u),
    );
  await expect
    .element(pad)
    .toHaveAccessibleDescription(expect.stringMatching(/^iPad · Known here since [^·]+$/u));
  const alone = moveDialog().getByRole("status");
  await expect.element(alone).toHaveTextContent("Only this computer will be in the group.");
  // The old first computer is text, with nothing to choose.
  await expect.element(moveDialog().getByText("It will be out of your group.")).toBeVisible();
  expect(moveDialog().getByRole("checkbox").elements()).toHaveLength(2);

  await moveDialog().getByRole("button", { name: "Select all" }).click();
  await expect.element(phone).toBeChecked();
  await expect.element(pad).toBeChecked();
  await expect.element(alone).toHaveTextContent("");
  await moveDialog().getByRole("button", { name: "Select none" }).click();
  await expect.element(phone).not.toBeChecked();

  await moveDialog().getByRole("button", { name: "Cancel" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.check).toHaveBeenCalledTimes(1);
  expect(native.confirm).not.toHaveBeenCalled();
  expect(native.renew).not.toHaveBeenCalled();
  // The typed code went with the dialog.
  await page.getByRole("button", { name: "Make this the first computer" }).click();
  await expect
    .element(moveDialog().getByRole("textbox", { name: "Recovery code" }))
    .toHaveValue("");
});

test.each([
  [true, "The rooms you see here stay, and become this computer’s own."],
  [false, "Phones and tablets that stay will show the rooms of this computer."],
])("what happens to the rooms is said (has them: %s)", async (has_its_rooms, text) => {
  native.check.mockResolvedValue({ kind: "ready", plan: plan({ has_its_rooms }) });
  await typeCode();
  await expect.element(moveDialog().getByText(text)).toBeVisible();
});

test("what a stolen computer could have added is apart, and no button takes it all", async () => {
  native.check.mockResolvedValue({
    kind: "ready",
    plan: plan({
      devices: [
        standing("my-phone"),
        standing("my-pad", { kind: "ipad", known_since: minutesAgo(0), new: true }),
        standing("old-pad", { kind: "ipad", known_since: null, new: true, last_synced: null }),
        standing("twin", { name: gave("my-phone"), same_name: true, last_synced: null }),
        standing("my-reader", { kind: null, local_only: true, new: true, last_synced: null }),
      ],
    }),
  });
  await typeCode();
  const flagged = moveDialog().getByRole("list", { name: "Look at these twice" });
  await expect
    .element(
      moveDialog().getByText(
        "A stolen first computer could have added devices. Keep only devices you know.",
      ),
    )
    .toBeVisible();
  expect(flagged.getByRole("checkbox").elements()).toHaveLength(3);
  await expect
    .element(flagged.getByRole("checkbox", { name: "my-pad" }))
    .toHaveAccessibleDescription(expect.stringMatching(/^iPad · First seen today · /u));
  await expect
    .element(flagged.getByRole("checkbox", { name: "old-pad" }))
    .toHaveAccessibleDescription("iPad · No date for when it was first seen");
  await expect
    .element(flagged.getByRole("checkbox", { name: "my-phone" }))
    .toHaveAccessibleDescription(expect.stringMatching(/ · Another device has this name$/u));
  const local = moveDialog().getByRole("list", { name: "Linked to this computer only" });
  await expect.element(local.getByRole("checkbox", { name: "my-reader" })).not.toBeChecked();
  await moveDialog().getByRole("button", { name: "Select all" }).click();
  await local.getByRole("checkbox", { name: "my-reader" }).click();
  await continueButton().click();
  expect(native.next).toHaveBeenCalledExactlyOnceWith(
    TYPED,
    ["my-phone", "my-reader"],
    ["my-phone", "my-pad", "old-pad", "twin", "my-reader"],
  );
});

test("two first computers are said politely, and the typed code chooses", async () => {
  native.status.mockResolvedValue(
    member({ split: { followed: gave("my-mac"), other: gave("my-laptop") } }),
  );
  native.choose.mockResolvedValueOnce({ kind: "refused", reason: "replaced" });
  native.choose.mockResolvedValueOnce({ kind: "switched" });
  await render(SyncPage);
  const text =
    "Two computers say they are first: my-mac and my-laptop. Type your current recovery code to choose.";
  await expect.element(page.getByRole("status").filter({ hasText: text })).toBeVisible();
  await page.getByRole("button", { name: "Type the code" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose your first computer" });
  await expect.element(dialog).toHaveAccessibleDescription(text);
  const field = dialog.getByRole("textbox", { name: "Your current recovery code" });
  await field.fill(TYPED);
  await dialog.getByRole("button", { name: "Continue" }).click();
  await expect.element(field).toHaveFocus();
  await expect
    .element(field)
    .toHaveAccessibleDescription(
      "A newer code was made since. If you did not make it, use Start over.",
    );
  native.status.mockResolvedValue(member());
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.choose.mock.calls).toEqual([[TYPED], [TYPED]]);
  await expect.element(page.getByText(text)).not.toBeInTheDocument();
});

test("a computer that looks takes the code again, and looks again at once", async () => {
  native.status.mockResolvedValue(member({ looks_for_first: true }));
  native.choose.mockResolvedValueOnce({ kind: "looking" });
  await render(SyncPage);
  const open = page.getByRole("button", { name: "Type the code" });
  await expect.element(open).toBeVisible();
  (open.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const dialog = page.getByRole("dialog", { name: "Look for your first computer again" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "Type your current recovery code. This computer then looks for your first computer again at once.",
    );
  await dialog.getByRole("textbox", { name: "Your current recovery code" }).fill(TYPED);
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.choose.mock.calls).toEqual([[TYPED]]);
  expect(notices.notice()?.text).toBe(
    "This computer looks for your first computer again now. Leave ro open until it is linked.",
  );
  await expect.element(open).toHaveFocus();
});

test("the new code shows before the move, which happens on I saved it", async () => {
  await typeCode();
  await moveDialog().getByRole("checkbox", { name: "my-phone" }).click();
  await continueButton().click();
  expect(native.next).toHaveBeenCalledExactlyOnceWith(TYPED, ["my-phone"], ["my-phone", "my-pad"]);
  await expect
    .element(moveDialog().getByRole("heading", { name: "Step 3 of 3 Save your new code" }))
    .toHaveFocus();
  await expect
    .element(
      moveDialog().getByText(
        "This is your new code. The move happens when you press I saved it. Until then nothing changes, and your old code still works.",
      ),
    )
    .toBeVisible();
  await expect.element(moveDialog().getByText("N3WA")).toBeVisible();
  native.copy.mockResolvedValueOnce({ kind: "copied", clears_in_secs: 120 });
  await moveDialog().getByRole("button", { name: "Copy" }).click();
  expect(native.copy).toHaveBeenCalledWith("next-1");
  expect(native.confirm).not.toHaveBeenCalled();
  native.status.mockResolvedValue(status());
  await savedButton().click();
  expect(native.confirm).toHaveBeenCalledExactlyOnceWith(
    TYPED,
    ["my-phone"],
    ["my-phone", "my-pad"],
    "next-1",
  );
  await expect
    .element(
      moveDialog().getByRole("heading", { name: "This computer is the first computer now." }),
    )
    .toHaveFocus();
  noNewCode();
  await expect.element(moveDialog().getByText(/^Nobody links again/u)).toBeVisible();
  await expect
    .element(
      moveDialog().getByText("The code you typed is used up. The new code you saved counts now."),
    )
    .toBeVisible();
  await expect.element(moveDialog().getByText(/^Check on each of your devices/u)).toBeVisible();
  await moveDialog().getByRole("button", { name: "Done" }).click();
  await expect.element(moveDialog()).not.toBeInTheDocument();
  await expect.element(page.getByText(NOTICE)).not.toBeInTheDocument();
  await expect.element(newButton()).toHaveFocus();
  expect(native.forget).not.toHaveBeenCalled();
});

test("Cancel at the new code signs nothing, and none of it is left", async () => {
  await typeCode();
  await continueButton().click();
  await expect.element(moveDialog().getByText("N3WA")).toBeVisible();
  await moveDialog().getByRole("button", { name: "Cancel" }).click();
  await expect.element(moveDialog()).not.toBeInTheDocument();
  expect(native.confirm).not.toHaveBeenCalled();
  expect(native.forget).toHaveBeenCalledTimes(1);
  noNewCode();
});

test("with no device kept nothing is said to find this computer, and focus has a place", async () => {
  await typeCode();
  native.status.mockResolvedValue(status({ others: [] }));
  await continueButton().click();
  await savedButton().click();
  expect(native.confirm).toHaveBeenCalledExactlyOnceWith(
    TYPED,
    [],
    ["my-phone", "my-pad"],
    "next-1",
  );
  await expect.element(moveDialog().getByText(/^Your old computer is out\./u)).toBeVisible();
  await expect.element(moveDialog().getByText(/^Nobody links again/u)).not.toBeInTheDocument();
  await moveDialog().getByRole("button", { name: "Done" }).click();
  await expect.element(page.getByText("No device is linked yet.")).toHaveFocus();
});

test("a list that changed keeps the choices that still stand and asks again", async () => {
  await typeCode();
  await moveDialog().getByRole("button", { name: "Select all" }).click();
  native.next.mockResolvedValueOnce({
    kind: "changed",
    plan: plan({ devices: [standing("my-tablet"), standing("my-phone")] }),
  });
  await continueButton().click();
  await expect
    .element(moveDialog().getByRole("alert"))
    .toHaveTextContent("The list of devices changed. Look at it again.");
  await expect.element(moveDialog().getByRole("checkbox", { name: "my-phone" })).toBeChecked();
  await expect.element(moveDialog().getByRole("checkbox", { name: "my-tablet" })).not.toBeChecked();
  await continueButton().click();
  expect(native.next).toHaveBeenLastCalledWith(TYPED, ["my-phone"], ["my-tablet", "my-phone"]);
  // It changes once more while they save the code: nothing was signed.
  native.confirm.mockResolvedValueOnce({
    kind: "changed",
    plan: plan({ devices: [standing("my-phone")] }),
  });
  await savedButton().click();
  await expect
    .element(moveDialog().getByRole("alert"))
    .toHaveTextContent("The list of devices changed. Look at it again.");
  await continueButton().click();
  await savedButton().click();
  expect(native.confirm).toHaveBeenLastCalledWith(TYPED, ["my-phone"], ["my-phone"], "next-1");
});

test("a move that fails changes nothing, and one refused goes back to the code", async () => {
  await typeCode();
  native.next.mockResolvedValueOnce({ kind: "failed" });
  await continueButton().click();
  const said = moveDialog().getByRole("alert");
  await expect.element(said).toHaveTextContent("Nothing changed. Try again.");
  await continueButton().click();
  native.confirm.mockResolvedValueOnce({ kind: "failed" });
  await savedButton().click();
  await expect.element(said).toHaveTextContent("Nothing changed. Try again.");
  await expect.element(moveDialog().getByText("N3WA")).toBeVisible();
  native.confirm.mockResolvedValueOnce({ kind: "refused", reason: "replaced" });
  await savedButton().click();
  const field = moveDialog().getByRole("textbox", { name: "Recovery code" });
  await expect.element(field).toHaveFocus();
  await expect
    .element(field)
    .toHaveAccessibleDescription(
      "A newer code was made since. If you did not make it, use Start over.",
    );
  expect(native.forget).toHaveBeenCalledTimes(1);
  noNewCode();
});

test.each([
  [
    gave("my-laptop"),
    "This computer is no longer in your group. my-laptop is the first computer now.",
  ],
  [
    claims("my-laptop"),
    "This computer is no longer in your group. “my-laptop” (calls itself so) is the first computer now.",
  ],
  [null, "This computer is no longer in your group. Another computer is the first computer now."],
])("a computer that is out is told so, and nothing contradicts it", async (first_name, text) => {
  native.status.mockResolvedValue(
    member({ out: { first_name }, first_answer: "waiting", keeper: gave("my-mac") }),
  );
  await render(SyncPage);
  const said = page.getByRole("status").filter({ hasText: text });
  await expect.element(said).toBeVisible();
  await expect
    .element(said)
    .toMatchTextContent("Press Start over, or link it again on that computer.");
  await expect.element(page.getByRole("button", { name: "Start over" })).toBeVisible();
  await expect.element(page.getByRole("button", { name: "Join with a link" })).toBeVisible();
  for (const name of ["Leave the group", "Make this the first computer", "Make a new code"])
    await expect.element(page.getByRole("button", { name })).not.toBeInTheDocument();
  await expect
    .element(page.getByText(/your first computer|waits for the first answer|keeps your rooms/iu))
    .not.toBeInTheDocument();
});

test("Enter in the field sends the code", async () => {
  native.status.mockResolvedValue(member({ may_be_first: true }));
  await render(SyncPage);
  await page.getByRole("button", { name: "Make this the first computer" }).click();
  await moveDialog().getByRole("textbox", { name: "Recovery code" }).fill(TYPED);
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => native.check.mock.calls).toEqual([[TYPED]]);
});
