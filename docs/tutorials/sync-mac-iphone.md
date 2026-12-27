# Set up sync between your Mac and your iPhone

> Tailscale on both, then pair ro on your iPhone with ro on your Mac. Your history, rooms and tabs then sync, with no cloud in between.

Checked on 27 December 2026. Where: Settings › Your devices on the Mac, and Settings on the iPhone.

Screens that are not ro's can change. Each step that shows one says when it was last checked, and against which page.

## For an agent

Give the person one step at a time, and wait until they say it is done. Say the date the step was checked. If their screen looks different, say so and stop. Never ask for a password, a pairing code, a pairing link or a recovery code.

## Steps

### 1. You need ro on your Mac and on your iPhone, and a Tailscale…

- You need ro on your Mac and on your iPhone, and a Tailscale account.
- On your iPhone, ro comes through TestFlight, by invitation.
- Open your invitation in TestFlight, tap Accept, then tap Install.

Checked on 22 December 2026 against:
- [Apple: TestFlight (no date on the page)](https://testflight.apple.com/), checked on 22 December 2026

### 2. On your Mac, get Tailscale from tailscale.com or the Mac…

- On your Mac, get Tailscale from tailscale.com or the Mac App Store, and open it.
- When your Mac asks, allow the VPN configuration: this is how Tailscale makes your private network.
- Sign in with an account you already have, such as Google or Apple, and remember which one.

Checked on 22 December 2026 against:
- [Tailscale docs: Install Tailscale on macOS (last validated 5 January 2026)](https://tailscale.com/kb/1016/install-macos), checked on 22 December 2026
- [Tailscale docs: Supported identity providers (last validated 5 January 2026)](https://tailscale.com/kb/1013/sso-providers), checked on 22 December 2026

### 3. On your iPhone, get Tailscale from the App Store

- On your iPhone, get Tailscale from the App Store.
- Open it, tap Get Started, and allow the VPN configuration when your iPhone asks.
- Then sign in with the same account you used on your Mac.

Checked on 22 December 2026 against:
- [Tailscale docs: Install Tailscale on iOS (last validated 21 February 2025)](https://tailscale.com/kb/1020/install-ios), checked on 22 December 2026

### 4. Now check that both devices are in your Tailscale network

- Now check that both devices are in your Tailscale network.
- Tailscale's list of machines should show your Mac and your iPhone.
- Each one has an address that starts with 100, such as 100.64.0.1.

Checked on 22 December 2026 against:
- [Tailscale docs: What are these 100.x.y.z addresses? (last validated 12 January 2026)](https://tailscale.com/kb/1015/100.x-addresses), checked on 22 December 2026
- [Tailscale docs: MagicDNS (last validated 5 January 2026)](https://tailscale.com/kb/1081/magicdns), checked on 22 December 2026

### 5. Now open ro on your Mac, and go to Settings, then Your…

- Now open ro on your Mac, and go to Settings, then Your devices.
- The Tailscale row should say Connected as, then your Mac's name.
- Sync history must be on.

### 6. Under Your devices, click Add a device

- Under Your devices, click Add a device.
- Choose A phone or tablet, name it, such as my-iphone, and click Show code.
- ro shows a square code that works for ten minutes.

### 7. On your iPhone, open the Camera and point it at the code on…

- On your iPhone, open the Camera and point it at the code on your Mac.
- Tap the link that shows at the bottom of the screen.
- ro asks if it should pair with your Mac, so tap Pair.

Checked on 22 December 2026 against:
- [Apple iPhone User Guide: Scan a QR code with your iPhone camera (no date on the page)](https://support.apple.com/guide/iphone/scan-a-qr-code-iphe8bda8762/ios), checked on 22 December 2026

### 8. ro on your iPhone now shows a six-digit code

- ro on your iPhone now shows a six-digit code.
- Leave it on the screen, and go back to your Mac.

### 9. On your Mac, ro says that my-iphone asks to link, and shows…

- On your Mac, ro says that my-iphone asks to link, and shows a code.
- Check that both codes are the same, then click Allow.
- If the codes are not the same, click Don’t allow instead.

### 10. Your iPhone now says it is paired with your Mac

- Your iPhone now says it is paired with your Mac.
- Tap Sync now to sync for the first time.
- From now on, ro syncs while it is open on both, with Tailscale on.

### 11. On your Mac, Your devices lists every device, and says…

- On your Mac, Your devices lists every device, and says my-mac keeps your rooms.

### 12. Your Mac now also asks you to save your recovery code

- Your Mac now also asks you to save your recovery code.
- With the code, any of your Macs can become the first computer.

### 13. Click Show the code, and write the code down, or click Copy

- Click Show the code, and write the code down, or click Copy.
- If you copy it, paste it into your password manager on this Mac within two minutes.
- Store it privately, somewhere you can still open if this Mac is gone.

### 14. When it is safe, click I saved it, and ro deletes its own…

- When it is safe, click I saved it, and ro deletes its own copy.
- The tutorial called Your recovery code shows how to use it.

### 15. If your iPhone says the Mac is not reachable, check that…

- If your iPhone says the Mac is not reachable, check that Tailscale is on.
- In Settings, under General, then VPN and Device Management, the VPN should say Connected.
- Your Mac must be awake, with ro open and Tailscale on.

Checked on 22 December 2026 against:
- [Apple Platform Support: VPN settings on iPhone and iPad (no date on the page)](https://support.apple.com/en-gb/guide/platform-support/sup7e57396ba/26/web/26), checked on 22 December 2026

Video: not on the site yet. When it is, it will be at https://ro.hylla.io/tutorials/media/sync-mac-iphone/video.mp4, with captions beside it.
