/**
 * Tutorial: the recovery code. Three Macs of one group, all on ro's real Settings › Your devices: my-mac, the first
 * computer, where the code is shown and saved; my-laptop, which shows a new code and then becomes the first computer
 * with the old one; and my-studio, which later hears that both say they are first. The stage answers as desktop/src/sync_first.rs does (stage/mac-group.ts). The words follow frame/messages/en.json
 * (sync_recovery_*, sync_move_*, sync_split_*) and docs/sync.html; two first computers are told in
 * docs/security-model.md ("Two first computers"). The code is made up: it opens nothing in ro.
 */
import { tutorial } from "./kit/format.ts";
import type { Page } from "./kit/pw.ts";
import { laptop, mac, openStage, preload, showLaptop, showMac, showStudio, studio } from "./scenes.ts";
import { NEW_RECOVERY_CODE, RECOVERY_CODE } from "./stage/bus.ts";

const FIRST = "On my-mac, your first computer";
const codeDialog = (page: Page) => mac(page).getByRole("dialog", { name: "Your recovery code" });
const moveDialog = (page: Page) => laptop(page).getByRole("dialog", { name: "Make this the first computer" });
const newCodeDialog = (page: Page) => laptop(page).getByRole("dialog", { name: "Make a new recovery code?" });
const splitDialog = (page: Page) => studio(page).getByRole("dialog", { name: "Choose your first computer" });
/** The code saved last in this story: the second new one the stage makes (stage/mac-group.ts). */
const LATEST_CODE = NEW_RECOVERY_CODE.replaceAll("NEW1", "NEW2");

export default tutorial({
  id: "recovery-code",
  title: "Your recovery code",
  summary: "Save the code that can make another of your Macs the first computer, and use it when your first computer is lost.",
  device: "desk",
  where: "Settings › Your devices, on your Macs",
  checkedOn: "2026-12-27",
  poster: 2,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true, group: true, studio: true });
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
          say: "Write it down, or click Copy and paste it into your password manager on this Mac within two minutes.",
          do: async (page, kit) => {
            await kit.tap(codeDialog(page).getByRole("button", { name: "Copy", exact: true }));
            await kit.see(codeDialog(page).getByText(/^Copied, for this Mac only\. ro clears it from the clipboard in 2 min\., or copy something else to clear it sooner\./));
          },
        },
        { say: "Keep it where only you can read it, and where you can reach it without this Mac." },
        {
          say: "This Mac holds a copy until you click I saved it.",
          do: async (page, kit) => kit.see(codeDialog(page).getByText(/This computer holds a copy until you press I saved it\./)),
        },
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
          say: "If your first computer is stolen, first remove it from your Tailscale network.",
        },
        {
          say: "Then, or when you lose it or give it away, open ro on another Mac in your group.",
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
            for (const name of [/my-iphone/, /my-studio/]) {
              const device = moveDialog(page).getByRole("checkbox", { name });
              kit.check(!(await device.isChecked()), "a device is ticked before its person ticks it");
              await kit.tap(device);
              kit.check(await device.isChecked(), "the device is not ticked");
            }
          },
        },
        {
          say: "If you see Look at these twice, those devices are new or share a name: keep only devices you know.",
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
          say: "Click Continue, and ro shows your new recovery code before anything changes.",
          do: async (page, kit) => {
            await kit.tap(moveDialog(page).getByRole("button", { name: "Continue" }));
            const groups = moveDialog(page).getByRole("list", { name: "Recovery code" });
            await kit.see(groups);
            const shown = (await groups.getByRole("listitem").allInnerTexts()).map((text) => text.trim()).join(" ");
            kit.check(shown === NEW_RECOVERY_CODE, "the code to come is not the new one");
            await kit.see(moveDialog(page).getByText(/The move happens when you press I saved it\./));
          },
        },
        { say: "Save it as you saved the first one, because ro does not show it again." },
        { say: "If you click Cancel here, nothing changes, and your old code still works." },
      ],
    },
    {
      beats: [
        {
          say: "Click I saved it, and this Mac takes over.",
          do: async (page, kit) => {
            await kit.tap(moveDialog(page).getByRole("button", { name: "I saved it" }));
            await kit.see(moveDialog(page).getByRole("heading", { name: "This computer is the first computer now." }));
          },
        },
        {
          say: "You do not link the devices you kept again: each finds this Mac when it is on and connects.",
          do: async (page, kit) => kit.see(moveDialog(page).getByText(/^Nobody links again:/)),
        },
        {
          say: "The code you typed is used up, so throw it away: your new code counts now.",
          do: async (page, kit) => kit.see(moveDialog(page).getByText(/^The code you typed is used up\./)),
        },
        {
          say: "Check on each of your devices that it names this Mac as your first computer.",
          do: async (page, kit) => kit.see(moveDialog(page).getByText(/^Check on each of your devices/)),
        },
        { say: "What the old computer synced before stays on it, so erase it before you give it away." },
      ],
    },
    {
      beats: [
        {
          say: "Click Done.",
          do: async (page, kit) => kit.tap(moveDialog(page).getByRole("button", { name: "Done" })),
        },
        {
          say: "If you lose both your first computer and the code, click Start over, and link your other devices again.",
          do: async (page, kit) => kit.see(laptop(page).getByRole("button", { name: "Start over" })),
        },
      ],
    },
    {
      beats: [
        {
          say: "If someone may have seen your code, click Make a new code on your first computer.",
          do: async (page, kit) => {
            await kit.tap(laptop(page).getByRole("button", { name: "Make a new code" }));
            await kit.see(newCodeDialog(page).getByText(/^The old code stops working on each computer/));
          },
        },
        {
          say: "This Mac no longer holds your code, so type it, and click Continue.",
          do: async (page, kit) => {
            await kit.type(newCodeDialog(page).getByRole("textbox", { name: "Your current recovery code" }), NEW_RECOVERY_CODE);
            await kit.tap(newCodeDialog(page).getByRole("button", { name: "Continue" }));
          },
        },
        {
          say: "ro shows your new code, so save it as you saved the others.",
          do: async (page, kit) => kit.see(newCodeDialog(page).getByRole("list", { name: "Recovery code" })),
        },
        {
          say: "Until you click I saved it, your old code still works.",
          do: async (page, kit) => kit.see(newCodeDialog(page).getByText(/Until then your old code still works\./)),
        },
      ],
    },
    {
      beats: [
        {
          say: "Click I saved it, and the new code counts.",
          do: async (page, kit) => {
            await kit.tap(newCodeDialog(page).getByRole("button", { name: "I saved it" }));
            await kit.see(laptop(page).getByText("This computer does not hold the code. You need it to make a new one."));
          },
        },
        { say: "An old code stops working on each computer once it hears of the new one." },
      ],
    },
    {
      beats: [
        {
          say: "Rarely, two computers both say they are first, because one code was used twice.",
          do: async (page, kit) => {
            await showStudio(page, { screen: "settings", section: "sync" });
            const notice = studio(page).getByText(/^Two computers say they are first: .*my-laptop.* and .*my-mac.*\. Type your current recovery code to choose\./).first();
            await notice.scrollIntoViewIfNeeded();
            await kit.see(notice);
          },
        },
        { say: "On a Mac that hears of both, Your devices says so, and asks you to choose with your code." },
      ],
    },
    {
      beats: [
        {
          say: "Click Type the code, and type your current recovery code.",
          do: async (page, kit) => {
            await kit.tap(studio(page).getByRole("button", { name: "Type the code" }));
            await kit.type(splitDialog(page).getByRole("textbox", { name: "Your current recovery code" }), LATEST_CODE);
          },
        },
      ],
    },
    {
      beats: [
        {
          say: "Click Continue, and this Mac goes by the computer your code belongs to.",
          do: async (page, kit) => {
            await kit.tap(splitDialog(page).getByRole("button", { name: "Continue" }));
            await kit.check(!(await studio(page).getByText(/^Two computers say they are first/).isVisible()), "the warning is still there");
          },
        },
        { say: "If anyone else saw one of your codes, a used one too, click Start over instead." },
      ],
    },
  ],
});
