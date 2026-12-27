/**
 * Tutorial: set up sync between your Mac and your iPhone. ro's own screens are real (Settings › Your devices on the Mac, and
 * ro on the iPhone on its stand-in); Tailscale's and Apple's screens are drawn pictures, each checked against the
 * public docs named in its step's sources on the day given. The steps and words of ro follow docs/sync.html and the
 * pairing code: frame/src/features/settings/lib/sync.ts (Mac), frame/src/app/mobile/copy.ts (iPhone) and
 * crates/ro-mobile/src/pairing.rs (the iPhone's question "Pair with your Mac?"). The recovery code notice comes with the
 * first linked device (desktop/src/sync_settings.rs, code_unsaved; words: frame/messages/en.json, sync_recovery_*).
 */
import { tutorial } from "./kit/format.ts";
import { SOURCES } from "./pictures.ts";
import { mac, openStage, phone, preload, pictureDesk, picturePhone, showMac, showPhone, showPicture } from "./scenes.ts";

const CHECKED = "2026-12-27";

export default tutorial({
  id: "sync-mac-iphone",
  title: "Set up sync between your Mac and your iPhone",
  summary: "Tailscale on both, then pair ro on your iPhone with ro on your Mac. Your history, rooms and tabs then sync, with no cloud in between.",
  device: "desk",
  where: "Settings › Your devices on the Mac, and Settings on the iPhone",
  checkedOn: CHECKED,
  poster: 6,
  setup: async (page, kit) => {
    await openStage(page, kit.base);
    await preload(page, { mac: true, phone: true });
    await showPicture(page, "testflight-ro");
  },
  steps: [
    {
      pictures: ["testflight-ro"],
      sources: [SOURCES.TESTFLIGHT],
      beats: [
        { say: "You need ro on your Mac and on your iPhone, and a Tailscale account." },
        { say: "On your iPhone, ro comes through TestFlight, by invitation." },
        {
          say: "Open your invitation in TestFlight, tap Accept, then tap Install.",
          do: async (page, kit) => {
            await kit.tap(picturePhone(page).getByRole("button", { name: "Accept" }));
            await kit.tap(picturePhone(page).getByRole("button", { name: "Install" }));
          },
        },
      ],
    },
    {
      pictures: ["tailscale-sign-in"],
      sources: [SOURCES.TS_MAC, SOURCES.TS_SSO],
      beats: [
        { say: "On your Mac, get Tailscale from tailscale.com or the Mac App Store, and open it.", do: async (page) => showPicture(page, "tailscale-sign-in") },
        { say: "When your Mac asks, allow the VPN configuration: this is how Tailscale makes your private network." },
        {
          say: "Sign in with an account you already have, such as Google or Apple, and remember which one.",
          do: async (page, kit) => {
            await kit.tap(pictureDesk(page).getByRole("button", { name: "Sign in with Google" }));
            await kit.see(pictureDesk(page).getByText("Signed in."));
          },
        },
      ],
    },
    {
      pictures: ["app-store-tailscale", "tailscale-vpn-alert", "tailscale-sign-in"],
      sources: [SOURCES.TS_IOS],
      beats: [
        {
          say: "On your iPhone, get Tailscale from the App Store.",
          do: async (page, kit) => {
            await showPicture(page, "app-store-tailscale");
            await kit.tap(picturePhone(page).getByRole("button", { name: "Get" }));
          },
        },
        {
          say: "Open it, tap Get Started, and allow the VPN configuration when your iPhone asks.",
          do: async (page, kit) => {
            await showPicture(page, "tailscale-vpn-alert");
            await kit.tap(picturePhone(page).getByRole("button", { name: "Allow", exact: true }));
          },
        },
        {
          say: "Then sign in with the same account you used on your Mac.",
          do: async (page, kit) => {
            await showPicture(page, "tailscale-sign-in", "phone");
            await kit.tap(picturePhone(page).getByRole("button", { name: "Sign in with Google" }));
          },
        },
      ],
    },
    {
      pictures: ["tailscale-machines"],
      sources: [SOURCES.TS_IPS, SOURCES.TS_DNS],
      beats: [
        { say: "Now check that both devices are in your Tailscale network.", do: async (page) => showPicture(page, "tailscale-machines") },
        { say: "Tailscale's list of machines should show your Mac and your iPhone.", do: async (page, kit) => kit.see(pictureDesk(page).locator("#row-iphone")) },
        { say: "Each one has an address that starts with 100, such as 100.64.0.1." },
      ],
    },
    {
      beats: [
        { say: "Now open ro on your Mac, and go to Settings, then Your devices.", do: async (page, kit) => {
          await showMac(page);
          await kit.see(mac(page).getByRole("heading", { name: "Your devices", exact: true, level: 1 }));
        } },
        { say: "The Tailscale row should say Connected as, then your Mac's name.", do: async (page, kit) => kit.see(mac(page).getByText("Connected as my-mac.example.ts.net")) },
        { say: "Sync history must be on.", do: async (page, kit) => kit.see(mac(page).getByRole("switch", { name: "Sync history" })) },
      ],
    },
    {
      beats: [
        { say: "Under Your devices, click Add a device.", do: async (page, kit) => kit.tap(mac(page).getByRole("button", { name: "Add a device", exact: true })) },
        {
          say: "Choose A phone or tablet, name it, such as my-iphone, and click Show code.",
          do: async (page, kit) => {
            await kit.tap(mac(page).getByRole("radio", { name: "A phone or tablet" }));
            await kit.type(mac(page).getByRole("textbox", { name: "Device name" }), "my-iphone");
            await kit.tap(mac(page).getByRole("button", { name: "Show code" }));
          },
        },
        { say: "ro shows a square code that works for ten minutes.", do: async (page, kit) => kit.see(mac(page).getByRole("img", { name: "QR code to link my-iphone" })) },
      ],
    },
    {
      pictures: ["iphone-camera"],
      sources: [SOURCES.QR],
      beats: [
        { say: "On your iPhone, open the Camera and point it at the code on your Mac.", do: async (page) => showPicture(page, "iphone-camera") },
        { say: "Tap the link that shows at the bottom of the screen.", do: async (page, kit) => kit.tap(picturePhone(page).getByRole("button", { name: "ro: open the link" })) },
        {
          say: "ro asks if it should pair with your Mac, so tap Pair.",
          do: async (page, kit) => kit.tap(picturePhone(page).getByRole("alertdialog", { name: "Pair with your Mac?" }).getByRole("button", { name: "Pair" })),
        },
      ],
    },
    {
      beats: [
        {
          say: "ro on your iPhone now shows a six-digit code.",
          do: async (page, kit) => {
            await showPhone(page);
            await kit.see(phone(page).getByText("Pairing with my-mac.example.ts.net"));
            await kit.see(phone(page).getByLabel("Code 4 7 2 9 1 5"));
            await kit.see(phone(page).getByText("Check that your Mac shows 472 915"));
            // The phone's own name is the one the Mac lists it by.
            await kit.check(await phone(page).getByText("my-iphone", { exact: true }).isVisible(), "the iPhone does not call itself my-iphone");
          },
        },
        { say: "Leave it on the screen, and go back to your Mac." },
      ],
    },
    {
      beats: [
        {
          say: "On your Mac, ro says that my-iphone asks to link, and shows a code.",
          do: async (page, kit) => {
            await showMac(page);
            await kit.see(mac(page).getByRole("dialog").getByText("my-iphone asks to link.", { exact: true }));
          },
        },
        {
          say: "Check that both codes are the same, then click Allow.",
          do: async (page, kit) => kit.tap(mac(page).getByRole("dialog").getByRole("button", { name: "Allow", exact: true })),
        },
        { say: "If the codes are not the same, click Don’t allow instead.", do: async (page, kit) => kit.see(mac(page).getByRole("heading", { name: "my-iphone" })) },
      ],
    },
    {
      beats: [
        {
          say: "Your iPhone now says it is paired with your Mac.",
          do: async (page, kit) => {
            await showPhone(page);
            await kit.see(phone(page).getByText("Paired with my-mac"));
          },
        },
        {
          say: "Tap Sync now to sync for the first time.",
          do: async (page, kit) => {
            await kit.tap(phone(page).getByRole("button", { name: "Sync now" }));
            await kit.see(phone(page).getByText("Last synced just now", { exact: true }));
            // The sync brought the rooms too: they no longer read as not synced.
            await kit.see(phone(page).getByText("Rooms last synced just now", { exact: true }));
          },
        },
        { say: "From now on, ro syncs while it is open on both, with Tailscale on." },
      ],
    },
    {
      beats: [
        {
          say: "On your Mac, Your devices lists every device, and says my-mac keeps your rooms.",
          do: async (page, kit) => {
            await showMac(page);
            await kit.see(mac(page).getByRole("heading", { name: "my-iphone" }));
            await kit.see(mac(page).getByText("iPhone · Awake"));
            await kit.see(mac(page).getByText("my-mac keeps your rooms."));
          },
        },
      ],
    },
    {
      beats: [
        {
          say: "Your Mac now also asks you to save your recovery code.",
          do: async (page, kit) => {
            const notice = mac(page).getByRole("heading", { name: "Save your recovery code" });
            await notice.scrollIntoViewIfNeeded();
            await kit.see(notice);
          },
        },
        { say: "With the code, any of your Macs can become the first computer." },
      ],
    },
    {
      beats: [
        { say: "Click Show the code, and write the code down, or click Copy.", do: async (page, kit) => {
          await kit.tap(mac(page).getByRole("button", { name: "Show the code" }));
          await kit.see(mac(page).getByRole("dialog", { name: "Your recovery code" }).getByRole("list", { name: "Recovery code" }));
        } },
        { say: "If you copy it, paste it into your password manager on this Mac within two minutes." },
        { say: "Store it privately, somewhere you can still open if this Mac is gone." },
      ],
    },
    {
      beats: [
        {
          say: "When it is safe, click I saved it, and ro deletes its own copy.",
          do: async (page, kit) => {
            await kit.tap(mac(page).getByRole("dialog", { name: "Your recovery code" }).getByRole("button", { name: "I saved it" }));
            await kit.see(mac(page).getByText("This computer does not hold the code. You need it to make a new one."));
          },
        },
        { say: "The tutorial called Your recovery code shows how to use it." },
      ],
    },
    {
      pictures: ["ios-vpn-settings"],
      sources: [SOURCES.VPN],
      beats: [
        { say: "If your iPhone says the Mac is not reachable, check that Tailscale is on.", do: async (page) => showPicture(page, "ios-vpn-settings") },
        { say: "In Settings, under General, then VPN and Device Management, the VPN should say Connected.", do: async (page, kit) => kit.see(picturePhone(page).getByText("Connected")) },
        { say: "Your Mac must be awake, with ro open and Tailscale on." },
      ],
    },
  ],
});
