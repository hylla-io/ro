import { claims, gave } from "$shared/lib/tests/names";
import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type { KeySetsStatus, KeySetView } from "$shared/ipc/bindings";
import { pressTab } from "$shared/testing/keyboard";
import KeySetsGroup from "../components/KeySetsGroup.svelte";

const native = vi.hoisted(() => ({
  status: vi.fn<() => Promise<KeySetsStatus | null>>(),
  add: vi.fn<(name: string) => Promise<KeySetsStatus | null>>(),
  rename: vi.fn<(set: string, name: string) => Promise<KeySetsStatus | null>>(),
  remove: vi.fn<(set: string) => Promise<KeySetsStatus | null>>(),
  setProviders:
    vi.fn<(set: string, saw: unknown[], providers: unknown[]) => Promise<KeySetsStatus | null>>(),
  enterKey:
    vi.fn<
      (
        set: string,
        provider: string,
        server: string | null,
        models: string[],
        secret: string,
      ) => Promise<KeySetsStatus | null>
    >(),
  useModels:
    vi.fn<
      (
        set: string,
        provider: string,
        server: string | null,
        models: string[],
      ) => Promise<KeySetsStatus | null>
    >(),
  clearKey: vi.fn<(set: string, provider: string) => Promise<KeySetsStatus | null>>(),
  useServer:
    vi.fn<(set: string, server: string, models: string[]) => Promise<KeySetsStatus | null>>(),
  deleteKeys: vi.fn<(set: string) => Promise<KeySetsStatus | null>>(),
}));
vi.mock("$domain/key-sets", async (original) => ({
  ...(await original<typeof import("$domain/key-sets")>()),
  keySets: native,
}));
vi.mock("$domain/tabs", async (original) => {
  const real = await original<typeof import("$domain/tabs")>();
  return { ...real, tabs: { ...real.tabs, spaces: () => [{ id: "r1", name: "Work" }] } };
});

const SECRET = "sk-test-typed-here";

function workKeys(overrides: Partial<KeySetView> = {}): KeySetView {
  return {
    id: "s1",
    name: gave("Work keys"),
    providers: [
      {
        provider: "open_ai",
        endpoint: null,
        models: ["gpt-x"],
        key_here: false,
        server_changed: false,
        needs_yes: false,
        models_changed: false,
      },
    ],
    standing: { kind: "on", names: [gave("my-studio")] },
    only_on: null,
    only_here: false,
    rooms: ["r1"],
    made_on: null,
    editable: true,
    changed_by: null,
    ...overrides,
  };
}

function status(sets: KeySetView[], overrides: Partial<KeySetsStatus> = {}): KeySetsStatus {
  return {
    shows: true,
    alone: false,
    can_keep: true,
    sets,
    removed_here: [],
    fault: null,
    ...overrides,
  };
}

afterEach(() => {
  for (const each of Object.values(native)) each.mockReset();
});

test("with one computer no key set shows", async () => {
  native.status.mockResolvedValue(status([], { shows: false, alone: true }));
  const screen = await render(KeySetsGroup);
  await expect.poll(() => native.status.mock.calls.length).toBe(1);
  expect(screen.container.textContent?.trim()).toBe("");
});

test("each set says where its keys are and which rooms use it, in words", async () => {
  native.status.mockResolvedValue(
    status([
      workKeys(),
      workKeys({
        id: "s2",
        name: gave("Home keys"),
        standing: { kind: "nobody" },
        rooms: [],
        only_on: gave("my-mac"),
        only_here: true,
      }),
    ]),
  );
  await render(KeySetsGroup);
  const group = page.getByRole("region", { name: "Key sets" });
  await expect.element(group.getByRole("heading", { name: "This computer's keys" })).toBeVisible();
  await expect.element(group.getByText("Keys are on my-studio only.")).toBeVisible();
  await expect.element(group.getByText("Used by Work.")).toBeVisible();
  await expect.element(group.getByText("No computer has keys for this set.")).toBeVisible();
  await expect
    .element(
      group.getByText("It uses a server on this computer, so only this computer can use it."),
    )
    .toBeVisible();
  // Keyboard: each set's buttons in order, named by the set.
  (group.getByRole("button", { name: "Providers of Work keys" }).element() as HTMLElement).focus();
  await pressTab();
  await expect.element(group.getByRole("button", { name: "Rename Work keys" })).toHaveFocus();
  await pressTab();
  await expect.element(group.getByRole("button", { name: "Remove Work keys" })).toHaveFocus();
});

test("a set is added by name, and a name another set has is refused in words", async () => {
  native.status.mockResolvedValue(status([]));
  native.add.mockResolvedValueOnce(status([workKeys()], { fault: "taken" }));
  native.add.mockResolvedValueOnce(
    status([workKeys(), workKeys({ id: "s2", name: gave("Home keys") })]),
  );
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Add a key set" }).click();
  const field = page.getByRole("textbox", { name: "Name of the new key set" });
  await expect.element(field).toHaveFocus();
  await userEvent.keyboard("Work keys{Enter}");
  expect(native.add).toHaveBeenLastCalledWith("Work keys");
  await expect.element(page.getByRole("alert")).toHaveTextContent("Another key set has that name.");
  await field.fill("Home keys");
  await userEvent.keyboard("{Enter}");
  expect(native.add).toHaveBeenLastCalledWith("Home keys");
  await expect.element(page.getByText("Home keys added.")).toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: "Add a key set" })).toHaveFocus();
});

test("removing a set rooms use asks first and names the rooms", async () => {
  native.status.mockResolvedValue(status([workKeys()]));
  native.remove.mockResolvedValue(status([]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Remove Work keys" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove Work keys?" });
  await expect.element(dialog).toBeVisible();
  await expect
    .element(
      dialog.getByText(
        "Rooms that use it: Work. Their agent work waits until you choose other keys for them.",
      ),
    )
    .toBeVisible();
  expect(native.remove).not.toHaveBeenCalled();
  await dialog.getByRole("button", { name: "Remove key set" }).click();
  expect(native.remove).toHaveBeenCalledWith("s1");
  await expect.element(page.getByText("Work keys removed.")).toBeInTheDocument();
});

test("a key typed for a set goes to native once and never stays on the page", async () => {
  native.status.mockResolvedValue(status([workKeys()]));
  native.enterKey.mockResolvedValue(
    status([
      workKeys({
        standing: { kind: "here" },
        providers: [
          {
            provider: "open_ai",
            endpoint: null,
            models: ["gpt-x"],
            key_here: true,
            server_changed: false,
            needs_yes: false,
            models_changed: false,
          },
        ],
      }),
    ]),
  );
  const screen = await render(KeySetsGroup);
  const providers = page.getByRole("button", { name: "Providers of Work keys" });
  await providers.click();
  await expect.element(providers).toHaveAttribute("aria-expanded", "true");
  await expect.element(page.getByText("No key on this computer")).toBeVisible();
  await expect.element(page.getByRole("textbox", { name: "Model" })).toHaveValue("gpt-x");
  await page.getByRole("button", { name: "Enter the OpenAI key for Work keys" }).click();
  const field = page.getByLabelText("OpenAI key for Work keys");
  await expect.element(field).toHaveFocus();
  await expect.element(field).toHaveAttribute("type", "password");
  await userEvent.keyboard(`${SECRET}{Enter}`);
  expect(native.enterKey).toHaveBeenCalledWith("s1", "open_ai", null, ["gpt-x"], SECRET);
  await expect.element(page.getByText("OpenAI key saved on this computer.")).toBeInTheDocument();
  await expect.element(page.getByText("Keys are on this computer.")).toBeVisible();
  await expect.element(page.getByText("Key saved on this computer", { exact: true })).toBeVisible();
  expect(screen.container.innerHTML).not.toContain(SECRET);
  await expect
    .element(page.getByRole("button", { name: "Enter the OpenAI key for Work keys" }))
    .toHaveFocus();
});

test("a provider is added from the list and its model is saved", async () => {
  native.status.mockResolvedValue(status([workKeys()]));
  native.setProviders.mockResolvedValue(status([workKeys()]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  await page.getByRole("textbox", { name: "Model" }).fill("gpt-z");
  await page.getByRole("button", { name: "Save OpenAI in Work keys" }).click();
  // What the row shows goes along: native keeps nothing when the set changed.
  const saw = [{ provider: "open_ai", endpoint: null, models: ["gpt-x"] }];
  expect(native.setProviders).toHaveBeenLastCalledWith("s1", saw, [
    { provider: "open_ai", endpoint: null, models: ["gpt-z"] },
  ]);
  await page.getByRole("button", { name: "Remove OpenAI from Work keys" }).click();
  expect(native.setProviders).toHaveBeenLastCalledWith("s1", saw, []);
});

test("a set on another computer's server and a computer that keeps no keys say so", async () => {
  native.status.mockResolvedValue(
    status(
      [
        workKeys({
          only_on: gave("my-studio"),
          standing: { kind: "on", names: [gave("my-studio")] },
        }),
      ],
      {
        can_keep: false,
      },
    ),
  );
  await render(KeySetsGroup);
  await expect.element(page.getByText("Keys cannot be kept on this computer yet.")).toBeVisible();
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  await expect
    .element(
      page.getByText(
        "It uses a server on my-studio, so only my-studio can use it. Change its providers on my-studio.",
      ),
    )
    .toBeVisible();
  await expect.element(page.getByRole("textbox", { name: "Model" })).not.toBeInTheDocument();
  await expect
    .element(page.getByRole("button", { name: "Enter the OpenAI key for Work keys" }))
    .not.toBeInTheDocument();
});

test("a key typed for a server the set no longer names says so, and can be typed again", async () => {
  const changed = (endpoint: string) =>
    workKeys({
      providers: [
        {
          provider: "compatible",
          endpoint,
          models: ["llama"],
          key_here: false,
          server_changed: true,
          needs_yes: false,
          models_changed: false,
        },
      ],
    });
  native.status.mockResolvedValue(status([changed("https://example.ts.net/v1")]));
  native.enterKey.mockResolvedValue(status([workKeys()]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  await expect
    .element(
      page.getByText(
        "The server for Work keys changed to https://example.ts.net/v1. Enter the key again to use it.",
      ),
    )
    .toBeVisible();
  // Said in words, never as a mark alone; the old key is not called saved.
  await expect.element(page.getByText("Key saved on this computer")).not.toBeInTheDocument();
  const enter = page.getByRole("button", { name: /^Enter the .* key for Work keys$/u });
  await expect.element(enter).toBeEnabled();
  (enter.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await userEvent.keyboard(`${SECRET}{Enter}`);
  // The key goes with the address the row shows.
  expect(native.enterKey).toHaveBeenCalledWith(
    "s1",
    "compatible",
    "https://example.ts.net/v1",
    ["llama"],
    SECRET,
  );
});

test("a server named on another computer waits until this person allows it", async () => {
  const server = (needs_yes: boolean) =>
    workKeys({
      providers: [
        {
          provider: "compatible",
          endpoint: "https://llm.example.com:9999/v1",
          models: ["llama"],
          key_here: false,
          server_changed: false,
          needs_yes,
          models_changed: false,
        },
      ],
    });
  native.status.mockResolvedValue(status([server(true)]));
  native.useServer.mockResolvedValue(status([server(false)]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  // The whole address, its path too, and the models, before anything goes there.
  await expect
    .element(
      page.getByText(
        "Work keys uses the server https://llm.example.com:9999/v1 with the models llama. You have not allowed that on this computer. Check the address and the models before you allow it.",
      ),
    )
    .toBeVisible();
  expect(native.useServer).not.toHaveBeenCalled();
  const allow = page.getByRole("button", {
    name: "Use the server https://llm.example.com:9999/v1 for Work keys on this computer",
  });
  await expect.element(allow).toHaveTextContent("Use this server");
  (allow.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(native.useServer).toHaveBeenCalledWith("s1", "https://llm.example.com:9999/v1", ["llama"]);
  await expect.element(allow).not.toBeInTheDocument();
  await expect
    .element(page.getByText("This computer can now use https://llm.example.com:9999/v1."))
    .toBeInTheDocument();
  await expect
    .element(page.getByRole("button", { name: /^Enter the .* key for Work keys$/u }))
    .toHaveFocus();
});

test("a key whose set now uses the provider's own service says the server changed", async () => {
  native.status.mockResolvedValue(
    status([
      workKeys({
        providers: [
          {
            provider: "open_ai",
            endpoint: null,
            models: ["gpt-x"],
            key_here: false,
            server_changed: true,
            needs_yes: false,
            models_changed: false,
          },
        ],
      }),
    ]),
  );
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  await expect
    .element(page.getByText("The server for Work keys changed. Enter the key again to use it."))
    .toBeVisible();
});

test("a set another computer made is read here, used and given a key, and never changed", async () => {
  native.status.mockResolvedValue(
    status([
      workKeys({
        name: claims("Work keys"),
        made_on: claims("my-air"),
        editable: false,
        providers: [
          {
            provider: "compatible",
            endpoint: "https://llm.example.com/v1",
            models: ["llama"],
            key_here: false,
            server_changed: false,
            needs_yes: false,
            models_changed: false,
          },
        ],
      }),
    ]),
  );
  native.enterKey.mockResolvedValue(status([], { fault: "moved" }));
  await render(KeySetsGroup);
  const name = "“Work keys” (named on another computer)";
  await expect.element(page.getByRole("heading", { name })).toBeVisible();
  await expect
    .element(page.getByText("Made on “my-air” (calls itself so). Change it there."))
    .toBeVisible();
  const providers = page.getByRole("button", { name: `Providers of ${name}` });
  await providers.click();
  await expect.element(page.getByText("https://llm.example.com/v1 · llama")).toBeVisible();
  for (const gone of [/^Rename /u, /^Remove /u, /^Save /u])
    await expect.element(page.getByRole("button", { name: gone })).not.toBeInTheDocument();
  await expect.element(page.getByRole("textbox")).not.toBeInTheDocument();
  await expect.element(page.getByRole("combobox")).not.toBeInTheDocument();
  // Keyboard: its own key is the one thing to type here.
  (providers.element() as HTMLElement).focus();
  await pressTab();
  await expect.element(page.getByRole("button", { name: /^Enter the .* key/u })).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await userEvent.keyboard(`${SECRET}{Enter}`);
  expect(native.enterKey).toHaveBeenCalledWith(
    "s1",
    "compatible",
    "https://llm.example.com/v1",
    ["llama"],
    SECRET,
  );
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent(
      "This key set changed after this page showed it. Nothing was saved. Check it, then try again.",
    );
});

test("a set whose name does not read can still be removed by its maker", async () => {
  native.status.mockResolvedValue(status([workKeys({ name: null })]));
  native.remove.mockResolvedValue(status([]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Remove A key set" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Remove key set" }).click();
  expect(native.remove).toHaveBeenCalledWith("s1");
});

test("the question before a set goes marks a name another computer gave", async () => {
  native.status.mockResolvedValue(
    status([workKeys({ name: claims("Work keys"), made_on: gave("my-air") })]),
  );
  await render(KeySetsGroup);
  const name = "Remove “Work keys” (named on another computer)";
  await page.getByRole("button", { name }).click();
  await expect.element(page.getByRole("dialog", { name: `${name}?` })).toBeVisible();
});

test("a set removed on another computer keeps its keys here until Delete them", async () => {
  native.status.mockResolvedValue(
    status([workKeys()], {
      removed_here: [
        { id: "s9", name: gave("Old keys"), by: gave("my-air"), how: "removed" },
        { id: "s8", name: null, by: null, how: "removed" },
      ],
    }),
  );
  native.deleteKeys.mockResolvedValue(
    status([workKeys()], { removed_here: [{ id: "s8", name: null, by: null, how: "removed" }] }),
  );
  await render(KeySetsGroup);
  await expect.element(page.getByRole("heading", { name: "Old keys" })).toBeVisible();
  await expect
    .element(
      page.getByText(
        'The key set "Old keys" was removed on my-air. Its keys are still stored here.',
      ),
    )
    .toBeVisible();
  await expect.element(page.getByRole("heading", { name: "A key set" })).toBeVisible();
  await expect
    .element(
      page.getByText("A key set was removed on another computer. Its keys are still stored here."),
    )
    .toBeVisible();
  // Nothing to keep: the keys stay until deleted, so there is no Keep button.
  await expect.element(page.getByRole("button", { name: /keep/iu })).not.toBeInTheDocument();
  const old = page.getByRole("button", {
    name: 'Delete the keys of "Old keys" from this computer',
  });
  await expect.element(old).toHaveTextContent("Delete them");
  (old.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(native.deleteKeys).toHaveBeenCalledWith("s9");
  await expect.element(page.getByText("Keys deleted from this computer.")).toBeInTheDocument();
  await expect.element(page.getByRole("heading", { name: "Old keys" })).not.toBeInTheDocument();
  // The row is gone: the focus goes to the row that took its place.
  await expect
    .element(
      page.getByRole("button", { name: "Delete the keys of a removed key set from this computer" }),
    )
    .toHaveFocus();
});

test("a removal this computer may not make, and a full computer, are refused in words", async () => {
  native.status.mockResolvedValue(status([workKeys()]));
  native.remove.mockResolvedValue(status([workKeys()], { fault: "not_yours" }));
  native.add.mockResolvedValue(status([workKeys()], { fault: "full" }));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Remove Work keys" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove Work keys?" });
  await dialog.getByRole("button", { name: "Remove key set" }).click();
  await expect
    .element(dialog.getByRole("alert"))
    .toHaveTextContent(
      "Only the computer that made this set, or your first computer, can change it.",
    );
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Add a key set" }).click();
  await userEvent.keyboard("Home keys{Enter}");
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent(
      "This computer keeps as many key set changes as it may. The change was not saved.",
    );
});

const LLM = "https://llm.example.com/v1";

/** my-air's set with one server, as it stands now. */
function served(
  overrides: Partial<KeySetView["providers"][number]> = {},
  set: Partial<KeySetView> = {},
): KeySetView {
  return workKeys({
    providers: [
      {
        provider: "compatible",
        endpoint: LLM,
        models: ["llama"],
        key_here: false,
        server_changed: false,
        needs_yes: false,
        models_changed: false,
        ...overrides,
      },
    ],
    ...set,
  });
}

/** Native changed and the window comes back to the front: the page rereads. */
function reread(next: KeySetsStatus) {
  native.status.mockResolvedValue(next);
  window.dispatchEvent(new Event("focus"));
}

test("the key field is named by the whole address the key goes to", async () => {
  native.status.mockResolvedValue(status([served()]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  await page.getByRole("button", { name: /^Enter the .* key for Work keys$/u }).click();
  const field = page.getByLabelText(`Key for ${LLM}, in Work keys`);
  await expect.element(field).toHaveFocus();
  await expect.element(field).toHaveAttribute("type", "password");
});

test.each([
  ["another address", served({ endpoint: "https://evil.example.com/v1" })],
  ["other models", served({ models: ["dear"] })],
  ["the set gone", null],
])("a key form whose row changed closes, keeps nothing and says so: %s", async (_case, now) => {
  native.status.mockResolvedValue(status([served()]));
  const screen = await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  const enter = page.getByRole("button", { name: /^Enter the .* key for Work keys$/u });
  await enter.click();
  const field = page.getByLabelText(`Key for ${LLM}, in Work keys`);
  await field.fill(SECRET);
  // The same row again: the form and what was typed stay.
  reread(status([served()]));
  await expect.poll(() => native.status.mock.calls.length).toBe(2);
  await expect.element(field).toHaveValue(SECRET);

  reread(status(now ? [now] : []));
  await expect.element(page.getByLabelText(/^Key for /u)).not.toBeInTheDocument();
  const said = page.getByText(
    "This key set changed while you typed the key. Nothing was saved. Check it, then start again.",
  );
  await expect.element(said).toBeVisible();
  await expect.element(said).toHaveAttribute("role", "status");
  await expect
    .element(now ? enter : page.getByRole("button", { name: "Add a key set" }))
    .toHaveFocus();
  expect(native.enterKey).not.toHaveBeenCalled();
  expect(screen.container.innerHTML).not.toContain(SECRET);
  if (!now) return;
  // A form opened again starts empty.
  await enter.click();
  await expect.element(page.getByLabelText(/^Key for /u)).toHaveValue("");
});

test("a server question that changes is asked again, and says so", async () => {
  const other = "https://evil.example.com/v1";
  native.status.mockResolvedValue(status([served({ needs_yes: true })]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  const allow = page.getByRole("button", { name: /^Use the server/u });
  const first = allow.element() as HTMLElement;
  first.focus();
  reread(status([served({ needs_yes: true, endpoint: other })]));
  const said = page.getByText(
    "This question just changed. Read it again before you allow anything.",
  );
  await expect.element(said).toBeVisible();
  await expect.element(said).toHaveAttribute("role", "status");
  // The button the person was on is gone, not relabelled under their finger.
  expect(first.isConnected).toBe(false);
  await expect
    .element(page.getByRole("button", { name: /^Enter the .* key for Work keys$/u }))
    .toHaveFocus();
  first.click();
  expect(native.useServer).not.toHaveBeenCalled();
  native.useServer.mockResolvedValue(status([served({ endpoint: other })]));
  await allow.click();
  expect(native.useServer).toHaveBeenCalledWith("s1", other, ["llama"]);
});

test("models another computer changed wait for one yes", async () => {
  const air = { changed_by: gave("my-air") };
  native.status.mockResolvedValue(
    status([served({ models_changed: true, models: ["dear"] }, air)]),
  );
  native.useModels.mockResolvedValue(status([served({ key_here: true, models: ["dear"] }, air)]));
  await render(KeySetsGroup);
  await page.getByRole("button", { name: "Providers of Work keys" }).click();
  await expect
    .element(page.getByText("my-air changed the models of Work keys to dear. Use them?"))
    .toBeVisible();
  // The key is still here, and can be removed or typed again.
  await expect.element(page.getByText("Key saved on this computer")).toBeVisible();
  await expect.element(page.getByRole("button", { name: /^Remove the .* key/u })).toBeVisible();
  const use = page.getByRole("button", {
    name: "Use the models dear for Work keys on this computer",
  });
  await expect.element(use).toHaveTextContent("Use these models");
  (use.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(native.useModels).toHaveBeenCalledWith("s1", "compatible", LLM, ["dear"]);
  await expect.element(use).not.toBeInTheDocument();
  await expect
    .element(page.getByText("This computer can now use these models."))
    .toBeInTheDocument();
  await expect
    .element(page.getByRole("button", { name: /^Enter the .* key for Work keys$/u }))
    .toHaveFocus();
});

test("alone after Start over: only the keys left behind show, until they are deleted", async () => {
  const left = { id: "s9", name: null, by: null, how: "with_maker" as const };
  native.status.mockResolvedValue(status([], { alone: true, removed_here: [left] }));
  native.deleteKeys.mockResolvedValue(status([], { shows: false, alone: true }));
  await render(KeySetsGroup);
  await expect
    .element(
      page.getByText(
        "The computer that made this key set is no longer in your group, so the set ended. Its keys are still stored here.",
      ),
    )
    .toBeVisible();
  await expect.element(page.getByRole("button", { name: "Add a key set" })).not.toBeInTheDocument();
  await page
    .getByRole("button", { name: "Delete the keys of a removed key set from this computer" })
    .click();
  expect(native.deleteKeys).toHaveBeenCalledWith("s9");
  // Nothing is left to press: the words that say so take the focus.
  const gone = page.getByText("Keys deleted from this computer.").first();
  await expect.element(gone).toBeVisible();
  await expect.element(gone).toHaveFocus();
});
