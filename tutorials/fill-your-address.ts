/**
 * Tutorial: fill your address, a different one per room, on the Mac. ro's real Settings › Privacy & security ›
 * Addresses (AddressesGroup) on the stage's fake native side, then a made-up shop's form with ro's Fill Address button
 * and menu as a drawing (macOS draws them over the page in the app). The facts follow frame/messages/en.json
 * (addresses_*), crates/ro-core/src/addresses.rs (the room's address first, then the others; a strict room offers
 * none until chosen; only fields you can see in the focused form; never a password or a card), and
 * crates/ro-engine/src/platform/macos/address_fill.rs and address_fill.js (https pages; the page learns nothing
 * before the pick; ro never sends the form).
 */
import { tutorial } from "./kit/format.ts";
import type { Kit } from "./kit/kit.ts";
import type { Page } from "./kit/pw.ts";
import { SOURCES } from "./pictures.ts";
import { mac, openStage, pictureDesk, preload, showMac, showPicture } from "./scenes.ts";

const newAddress = (page: Page) => mac(page).getByRole("form", { name: "New address" });

/** Types an address into the open form, and saves it. */
async function fillAddress(page: Page, kit: Kit, label: string, city: string): Promise<void> {
  await kit.type(newAddress(page).getByRole("textbox", { name: "Label" }), label);
  await finishAddress(page, kit, label, city);
}

/** Types the rest of an address whose label is in, and saves it. */
async function finishAddress(page: Page, kit: Kit, label: string, city: string): Promise<void> {
  const form = newAddress(page);
  await kit.type(form.getByRole("textbox", { name: "First name" }), "Alex");
  await kit.type(form.getByRole("textbox", { name: "Last name" }), "Sample");
  await kit.type(form.getByRole("textbox", { name: "City" }), city);
  await kit.tap(form.getByRole("button", { name: "Save" }));
  await kit.see(mac(page).getByRole("button", { name: "Remove " + label }));
}

const typeAnAddress = (page: Page, kit: Kit) => kit.tap(mac(page).getByRole("button", { name: "Type an address…" }));

/** ro's own list box (a button that opens a list of options), as a person picks from it. */
async function pick(page: Page, kit: Kit, box: string, option: string): Promise<void> {
  const button = mac(page).getByRole("combobox", { name: box });
  await kit.tap(button);
  await kit.tap(mac(page).getByRole("option", { name: option, exact: true }));
  await kit.see(button, option);
  // The list leaves the page a moment after the pick; the next list opens once it has.
  await kit.until("the list to close", async () => (await mac(page).getByRole("listbox").count()) === 0);
}

export default tutorial({
  id: "fill-your-address",
  title: "Fill your address, a different one per room",
  summary: "Keep a few addresses in ro, and give each room its own. A form gets nothing until you pick one.",
  device: "desk",
  where: "Settings › Privacy & security › Addresses on the Mac, and a form on a secure page",
  checkedOn: "2026-12-22",
  poster: 4,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true });
    await showMac(page, { screen: "settings", section: "privacy" });
  },
  steps: [
    {
      beats: [
        { say: "On a Mac with macOS 27 or later, ro can fill your name and address into a form." },
        { say: "In Settings, under Privacy and security, find Addresses, and click Type an address.", do: typeAnAddress },
        { say: "Give it a label, such as Work, fill in what you want, and click Save.", do: async (page, kit) => fillAddress(page, kit, "Work", "Exampleby") },
      ],
    },
    {
      beats: [
        {
          say: "Add a second one the same way, such as Home.",
          do: async (page, kit) => {
            await typeAnAddress(page, kit);
            await kit.type(newAddress(page).getByRole("textbox", { name: "Label" }), "Home");
          },
        },
        { say: "Give it another city, and click Save.", do: async (page, kit) => finishAddress(page, kit, "Home", "Sampleton") },
        { say: "Your addresses stay on this Mac, and they do not sync." },
      ],
    },
    {
      beats: [
        {
          say: "Under Address in each room, pick Work for the Work room, and Home for Personal.",
          do: async (page, kit) => {
            await pick(page, kit, "Address for Work", "Work");
            await pick(page, kit, "Address for Personal", "Home");
          },
        },
        { say: "A strict room fills no address until you choose one here." },
      ],
    },
    {
      pictures: ["shop-address-form"],
      sources: [SOURCES.RO_ADDRESSES],
      beats: [
        {
          say: "On a secure page in the Work room, click a name or address field.",
          do: async (page, kit) => {
            await showPicture(page, "shop-address-form");
            await kit.tap(pictureDesk(page).getByRole("textbox", { name: "First name" }));
          },
        },
        {
          say: "Click Fill Address beside it: the Work room's address comes first.",
          do: async (page, kit) => {
            await kit.tap(pictureDesk(page).getByRole("button", { name: "Fill Address…" }));
            await kit.see(pictureDesk(page).getByRole("menuitem", { name: "Work (this room)" }));
          },
        },
        {
          say: "Pick one, and ro fills that form's fields.",
          do: async (page, kit) => {
            await kit.tap(pictureDesk(page).getByRole("menuitem", { name: "Work (this room)" }));
            await kit.see(pictureDesk(page).getByRole("status"), "Form filled.");
          },
        },
      ],
    },
    {
      beats: [
        { say: "The page gets nothing until you pick, and ro never sends the form for you." },
        { say: "ro fills only fields you can see, and never a password or a card number." },
      ],
    },
  ],
});
