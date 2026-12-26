/**
 * Tutorial: the recovery code. Two Macs of one group, both on ro's real Settings › Your devices: my-mac, the first
 * computer, where the code is shown and saved; and my-laptop, which becomes the first computer with it. The stage
 * answers as desktop/src/sync_first.rs does (stage/mac-group.ts). The words follow frame/messages/en.json
 * (sync_recovery_*, sync_move_*) and docs/sync.html. The code is made up: it opens nothing in ro.
 */
import { tutorial } from "./kit/format.ts";
import type { Page } from "./kit/pw.ts";
import { laptop, mac, openStage, preload, showLaptop, showMac } from "./scenes.ts";
import { RECOVERY_CODE } from "./stage/bus.ts";

const FIRST = "On my-mac, your first computer";
const codeDialog = (page: Page) => mac(page).getByRole("dialog", { name: "Your recovery code" });
const moveDialog = (page: Page) => laptop(page).getByRole("dialog", { name: "Make this the first computer" });
const newCodeDialog = (page: Page) => laptop(page).getByRole("dialog", { name: "Your recovery code" });

export default tutorial({
  id: "recovery-code",
  title: "Your recovery code",
  summary: "Save the code that can make another of your Macs the first computer, and use it when your first computer is lost.",
  device: "desk",
  where: "Settings › Your devices, on your Macs",
  checkedOn: "2026-12-25",
  poster: 2,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true, group: true });
    await showMac(page, { screen: "settings", section: "sync" }, FIRST);
  },
  steps: [
    {
      beats: [
        { say: "When your devices are linked, one Mac is your first computer, and only it adds and removes devices." },
        { say: "Your recovery code can make another of your Macs the first computer." },
        {
          say: "On your first computer, open Settings, then Your devices, and find Save your recovery code.",
          do: async (page, kit) => kit.see(mac(page).getByRole("heading", { name: "Save your recovery code" })),
        },
      ],
    },
    {
      beats: [
        { say: "Click Show the code.", do: async (page, kit) => kit.tap(mac(page).getByRole("button", { name: "Show the code" })) },
        {
          say: "The code is 14 groups of four letters and digits.",
          do: async (page, kit) => {
            const groups = codeDialog(page).getByRole("list", { name: "Recovery code" });
            await kit.see(groups);
            kit.check((await groups.getByRole("listitem").count()) === 14, "the code does not have 14 groups");
          },
        },
        {
          say: "Write it down, or click Copy and keep it in your password manager.",
          do: async (page, kit) => {
            await kit.tap(codeDialog(page).getByRole("button", { name: "Copy", exact: true }));
            await kit.see(codeDialog(page).getByText("Copied", { exact: true }));
          },
        },
        { say: "Keep it where only you can read it, and where you can reach it without this Mac." },
      ],
    },
    {
      beats: [
        { say: "When the code is safe, click I saved it.", do: async (page, kit) => kit.tap(codeDialog(page).getByRole("button", { name: "I saved it" })) },
        {
          say: "ro deletes its own copy, and cannot show you this code again.",
          do: async (page, kit) => kit.see(mac(page).getByText("This computer does not hold the code. You need it to make a new one.")),
        },
      ],
    },
    {
      beats: [
        {
          say: "If you lose your first computer, or before you give it away, open ro on another Mac in your group.",
          do: async (page) => showLaptop(page, { screen: "settings", section: "sync" }),
        },
        { say: "It must be a Mac: an iPhone or iPad cannot be the first computer." },
        {
          say: "In Settings, under Your devices, click Make this the first computer.",
          do: async (page, kit) => kit.tap(laptop(page).getByRole("button", { name: "Make this the first computer" })),
        },
        {
          say: "Type your recovery code; small letters are fine, and you can leave out the spaces.",
          do: async (page, kit) => kit.type(moveDialog(page).getByRole("textbox", { name: "Recovery code" }), RECOVERY_CODE),
        },
      ],
    },
    {
      beats: [
        {
          say: "Click Continue, and ro lists the other devices that this Mac knows in your group.",
          do: async (page, kit) => {
            await kit.tap(moveDialog(page).getByRole("button", { name: "Continue" }));
            await kit.see(moveDialog(page).getByRole("heading", { name: "These devices stay in your group" }));
          },
        },
        {
          say: "No device is ticked at first, so tick each one that stays, such as my-iphone.",
          do: async (page, kit) => {
            const phone = moveDialog(page).getByRole("checkbox", { name: /my-iphone/ });
            kit.check(!(await phone.isChecked()), "a device is ticked before its person ticks it");
            await kit.tap(phone);
            kit.check(await phone.isChecked(), "the device is not ticked");
          },
        },
        {
          say: "A device that you do not tick is out, and so is your old first computer.",
          do: async (page, kit) => kit.see(moveDialog(page).getByText("It will be out of your group.")),
        },
      ],
    },
    {
      beats: [
        {
          say: "Click Make this the first computer, and this Mac takes over.",
          do: async (page, kit) => {
            await kit.tap(moveDialog(page).getByRole("button", { name: "Make this the first computer" }));
            await kit.see(moveDialog(page).getByRole("heading", { name: "This computer is the first computer now." }));
          },
        },
        {
          say: "You do not link the devices you kept again: each finds this Mac when it is on and connects.",
          do: async (page, kit) => kit.see(moveDialog(page).getByText(/^Nobody links again:/)),
        },
        { say: "Your other devices learn of the change once they reach a device that knows." },
        { say: "What the old computer synced before stays on it, so erase it before you give it away." },
      ],
    },
    {
      beats: [
        {
          say: "If someone may have your code or your old computer, click Make a new code.",
          do: async (page, kit) => {
            await kit.tap(moveDialog(page).getByRole("button", { name: "Make a new code" }));
            await kit.see(newCodeDialog(page).getByRole("list", { name: "Recovery code" }));
          },
        },
        { say: "Save the new code, then click I saved it.", do: async (page, kit) => kit.tap(newCodeDialog(page).getByRole("button", { name: "I saved it" })) },
        { say: "The old code stops working on each computer once it hears of the new one." },
        {
          say: "If you lose both your first computer and the code, click Start over, and link your other devices again.",
          do: async (page, kit) => kit.see(laptop(page).getByRole("button", { name: "Start over" })),
        },
      ],
    },
  ],
});
