/**
 * Tutorial: report a fault to GitHub, from the Mac and from the iPhone. ro's real report sheet (ReportDialog and
 * ReportForm) on the stage's fake native side, GitHub's new-issue page as a drawing with made-up words, and ro's real
 * screenshot bar on the iPhone stand-in. The facts follow frame/src/features/report (the picture is copied, never
 * uploaded; device info only when ticked; GitHub opens in a new tab with the form filled), crates/ro-core/src/commands.rs
 * (Control-Command-R, Help › Report a fault…), frame/src/app/mobile (the bar after a screenshot; ro never gets the
 * picture), docs/support.html, and ro's issue form (.github/ISSUE_TEMPLATE/bug_report.yml).
 */
import { tutorial } from "./kit/format.ts";
import { SOURCES } from "./pictures.ts";
import { mac, onPhone, openStage, phone, pictureDesk, preload, showMac, showPhone, showPicture } from "./scenes.ts";

const sheet = (page: Parameters<typeof mac>[0]) => mac(page).getByRole("dialog", { name: "Report a fault" });

export default tutorial({
  id: "report-a-fault",
  title: "Report a fault to GitHub",
  summary: "Write a report in ro, read every word, then open GitHub and send it there. ro copies your picture, and you paste it. ro uploads nothing.",
  device: "desk",
  where: "Help › Report a fault… on the Mac (Control-Command-R), and the bar after a screenshot on iPhone",
  checkedOn: "2026-12-22",
  poster: 2,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true, phone: true });
    await showMac(page, { screen: "browser", page: "plain" });
  },
  steps: [
    {
      beats: [
        {
          say: "To report a fault on your Mac, press Control-Command-R, or choose Help, then Report a fault.",
          do: async (page, kit) => {
            await page.locator("#mac").focus();
            await kit.key("Control+Meta+R", "⌃⌘R");
            await kit.see(sheet(page));
          },
        },
        {
          say: "Answer the questions: the first line of your first answer becomes the title.",
          do: async (page, kit) => {
            await kit.type(sheet(page).getByRole("textbox", { name: "What happened?" }), "The window went blank after I closed a tab");
            await kit.see(sheet(page).getByRole("textbox", { name: "Title", exact: true }));
          },
        },
      ],
    },
    {
      beats: [
        {
          say: "To add a screenshot, click Add a picture, or paste one.",
          do: async (page, kit) => {
            await kit.see(sheet(page).getByRole("button", { name: "Add a picture…" }));
            // The file the Mac's own chooser would give: a screenshot of the stage, made here.
            const picture = await page.screenshot({ type: "png", clip: { x: 0, y: 64, width: 640, height: 400 } });
            await sheet(page).locator('input[type="file"]').setInputFiles({ name: "screenshot.png", mimeType: "image/png", buffer: picture });
            await kit.see(sheet(page).getByRole("button", { name: "Remove picture" }));
          },
        },
        {
          say: "Device info goes in only if you tick it.",
          do: async (page, kit) => kit.tap(sheet(page).getByRole("checkbox", { name: "Add device info" })),
        },
        { say: "Under This is what will be sent, read every word first.", do: async (page, kit) => kit.see(sheet(page).getByRole("textbox", { name: "Text, as sent" })) },
      ],
    },
    {
      beats: [
        {
          say: "Click Open GitHub: ro copies the picture, and opens GitHub in a new tab.",
          do: async (page, kit) => {
            await kit.tap(sheet(page).getByRole("button", { name: "Open GitHub" }));
            await kit.see(sheet(page).getByText("Your picture is copied. Paste it into the page that opens."));
          },
        },
        { say: "ro uploads nothing: GitHub's form opens with your words in it." },
        { say: "Click Done to close the sheet.", do: async (page, kit) => kit.tap(sheet(page).getByRole("button", { name: "Done" })) },
      ],
    },
    {
      pictures: ["github-new-issue"],
      sources: [SOURCES.GH_NEW_ISSUE, SOURCES.GH_ATTACH, SOURCES.RO_FORM],
      beats: [
        {
          say: "On GitHub, click in the box What happened, and paste the picture with Command-V.",
          do: async (page, kit) => {
            await showPicture(page, "github-new-issue");
            await kit.tap(pictureDesk(page).getByRole("textbox", { name: "What happened?" }));
            await kit.key("Meta+V", "⌘V");
            await kit.see(pictureDesk(page).getByText("Your picture is pasted, and GitHub keeps it with the issue."));
          },
        },
        { say: "You need a GitHub account, and your report there is public." },
        { say: "Read it once more, then create the issue on GitHub's page." },
      ],
    },
    {
      sources: [SOURCES.SCREENSHOT],
      beats: [
        { say: "On iPhone, take a screenshot: press the side button and the volume up button together." },
        {
          say: "In ro, a small bar then asks if you want to report a fault.",
          do: async (page, kit) => {
            await showPhone(page);
            await onPhone(page, "screenshot");
            await kit.see(phone(page).getByRole("group", { name: "Report a fault with this picture?" }));
          },
        },
        {
          say: "Tap Report a fault, then pick the screenshot from Photos.",
          do: async (page, kit) => {
            await kit.tap(phone(page).getByRole("button", { name: "Report a fault", exact: true }));
            await kit.see(phone(page).getByRole("button", { name: "Add a picture…" }));
          },
        },
        { say: "ro does not see the screenshot: you pick it yourself." },
      ],
    },
  ],
});
