import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import { pressTab } from "$shared/testing/keyboard";
import AddressesGroup from "../components/AddressesGroup.svelte";

const BOOK = "addresses.book";
const OFFER = "addresses.offer";
const BANK = "01JFZ8Q2K3M4N5P6Q7R8S9T0V1";
const HOME_ROOM = "01JFZ8Q2K3M4N5P6Q7R8S9T0V2";

const native = vi.hoisted(() => ({
  values: new Map<string, string>(),
  saving: false,
  set: vi.fn(),
  spaces: [] as unknown[],
  access: vi.fn(),
  request: vi.fn(),
  find: vi.fn(),
  missing: vi.fn(),
}));
vi.mock("$domain/preferences", () => ({
  preferences: {
    value: (key: string) => native.values.get(key) ?? (key === "addresses.offer" ? "true" : ""),
    saving: () => native.saving,
    set: native.set,
  },
}));
vi.mock("$domain/tabs", () => ({ tabs: { spaces: () => native.spaces } }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    addressesContactsAccess: native.access,
    addressesContactsRequest: native.request,
    addressesContactsFind: native.find,
    addressesContactsMissing: native.missing,
  });
});

const space = (id: string, name: string, strict: boolean) => ({
  id,
  name,
  icon: null,
  color: 0,
  theme: null,
  tabs: 0,
  previews: [],
  login: null,
  protection: [
    { option: "strict", choice: strict ? "on" : "inherit", app_default: false, on: strict },
  ],
});

const typed = {
  id: "home",
  label: "Home",
  source: { kind: "typed", card: { city: "Lund", street: "Storgatan 1" } },
};

beforeEach(() => {
  native.values.clear();
  native.saving = false;
  native.spaces = [];
  native.access.mockResolvedValue("not_asked");
  native.request.mockResolvedValue("allowed");
  native.find.mockResolvedValue([]);
  native.missing.mockResolvedValue([]);
});
afterEach(() => vi.clearAllMocks());

const saved = () => JSON.parse(native.set.mock.calls.findLast(([key]) => key === BOOK)![1]);

test("the group says plainly what is kept, where, and when a page gets it", async () => {
  const screen = await render(AddressesGroup);
  await expect.element(page.getByRole("heading", { name: "Addresses", exact: true })).toBeVisible();
  const text = screen.container.textContent;
  expect(text).toContain("ro keeps what you type here, or only a link to a contact.");
  expect(text).toContain("It stays on this Mac and is not synced.");
  expect(text).toContain("A page gets nothing until you pick an address to fill.");
  const offer = page.getByRole("switch", { name: "Offer to fill addresses" });
  await expect.element(offer).toBeChecked();
  await offer.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith(OFFER, "false");
  // Contacts are never asked about just by opening Settings.
  expect(native.access).not.toHaveBeenCalled();
  expect(native.request).not.toHaveBeenCalled();
  expect(native.missing).not.toHaveBeenCalled();
});

test("a typed address is saved with its label, and a missing label is said, not saved", async () => {
  await render(AddressesGroup);
  await page.getByRole("button", { name: "Type an address…" }).click();
  const label = page.getByRole("textbox", { name: "Label" });
  await expect.element(label).toHaveFocus();
  await page.getByRole("button", { name: "Save" }).click();
  await expect.element(page.getByText("Give the address a label.")).toBeVisible();
  expect(native.set).not.toHaveBeenCalled();
  await label.fill("Home");
  await page.getByRole("textbox", { name: "First name" }).fill("  Ada ");
  await page.getByRole("textbox", { name: "Street address" }).fill("1 Main St\nFlat 3");
  await page.getByRole("textbox", { name: "City" }).fill("Lund");
  await page.getByRole("button", { name: "Save" }).click();
  const book = saved();
  expect(book.identities).toHaveLength(1);
  expect(book.identities[0]).toMatchObject({
    label: "Home",
    source: { kind: "typed", card: { given: "Ada", street: "1 Main St\nFlat 3", city: "Lund" } },
  });
  expect(book.identities[0].id).toMatch(/^[A-Za-z0-9-]+$/);
});

test("Escape closes the form and gives focus back to the button that opened it", async () => {
  await render(AddressesGroup);
  const open = page.getByRole("button", { name: "Type an address…" });
  await open.click();
  await expect.element(page.getByRole("textbox", { name: "Label" })).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  await expect.element(page.getByRole("textbox", { name: "Label" })).not.toBeInTheDocument();
  await expect.element(open).toHaveFocus();
});

test("removing an address is named for it and clears the choices that named it", async () => {
  native.values.set(
    BOOK,
    JSON.stringify({ identities: [typed], default: "home", rooms: { [BANK]: "home" } }),
  );
  await render(AddressesGroup);
  await expect.element(page.getByText("Typed in ro.")).toBeVisible();
  await page.getByRole("button", { name: "Remove Home" }).click();
  expect(saved()).toEqual({ identities: [] });
});

test("Contacts are asked for only when the person chooses their card", async () => {
  await render(AddressesGroup);
  await page.getByRole("button", { name: "Use my card" }).click();
  await vi.waitFor(() => expect(native.set).toHaveBeenCalled());
  expect(native.request).toHaveBeenCalledOnce();
  expect(saved().identities[0]).toMatchObject({ label: "My card", source: { kind: "me" } });
});

test("a refusal is said plainly and nothing is saved", async () => {
  native.access.mockResolvedValue("refused");
  const screen = await render(AddressesGroup);
  await page.getByRole("button", { name: "Use a contact…" }).click();
  await vi.waitFor(() =>
    expect(screen.container.textContent).toContain(
      "ro may not read Contacts. You can allow it in System Settings",
    ),
  );
  expect(native.request).not.toHaveBeenCalled();
  expect(native.set).not.toHaveBeenCalled();
  await expect
    .element(page.getByRole("searchbox", { name: "Find a contact" }))
    .not.toBeInTheDocument();
});

test("a chosen contact is kept as its identifier and name only", async () => {
  native.access.mockResolvedValue("allowed");
  native.find.mockResolvedValue([{ id: "ABC:ABPerson", name: "Mum" }]);
  await render(AddressesGroup);
  await page.getByRole("button", { name: "Use a contact…" }).click();
  const search = page.getByRole("searchbox", { name: "Find a contact" });
  await expect.element(search).toHaveFocus();
  await search.fill("mu");
  await userEvent.keyboard("{Enter}");
  await page.getByRole("button", { name: "Mum" }).click();
  expect(native.find).toHaveBeenCalledWith("mu");
  expect(saved().identities[0]).toMatchObject({
    label: "Mum",
    source: { kind: "contact", contact: "ABC:ABPerson" },
  });
  expect(Object.keys(saved().identities[0].source)).toEqual(["kind", "contact"]);
});

test("a contact that is gone is said so", async () => {
  native.values.set(
    BOOK,
    JSON.stringify({
      identities: [{ id: "mum", label: "Mum", source: { kind: "contact", contact: "ABC" } }],
    }),
  );
  native.missing.mockResolvedValue(["ABC"]);
  await render(AddressesGroup);
  await expect
    .element(page.getByText("ro cannot read this contact now.", { exact: false }))
    .toBeVisible();
  expect(native.missing).toHaveBeenCalledExactlyOnceWith(["ABC"]);
});

test("each room has its own named choice; a strict room says it fills none", async () => {
  native.values.set(BOOK, JSON.stringify({ identities: [typed] }));
  native.spaces = [space(HOME_ROOM, "Home room", false), space(BANK, "Bank", true)];
  const screen = await render(AddressesGroup);
  await expect
    .element(page.getByRole("heading", { name: "Address in each room", exact: true }))
    .toBeVisible();
  await expect.element(page.getByRole("combobox", { name: "Address for Bank" })).toBeVisible();
  await expect.element(page.getByRole("combobox", { name: "Address for Home room" })).toBeVisible();
  expect(screen.container.textContent).toContain(
    "A strict room fills no address until you choose one here.",
  );
  await expect
    .element(page.getByRole("combobox", { name: "Address for Bank" }))
    .toHaveTextContent("None (strict room)");
  await expect
    .element(page.getByRole("combobox", { name: "Address for Home room" }))
    .toHaveTextContent("App default");
});

test("the keyboard reaches the switch, then the buttons", async () => {
  await render(AddressesGroup);
  await pressTab();
  await expect.element(page.getByRole("switch", { name: "Offer to fill addresses" })).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("button", { name: "Type an address…" })).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("button", { name: "Use my card" })).toHaveFocus();
});
