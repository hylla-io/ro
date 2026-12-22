/**
 * The drawn pictures: screens that are not ro's (Tailscale's, Apple's, GitHub's, and the one iOS dialog ro asks
 * through), and the few of ro's own that macOS draws (a tab's menu, the Fill Address button over a page), rebuilt by
 * hand as plain HTML under stage/pictures with made-up names. No logo or artwork is copied: a neutral box
 * with the company's name stands in. Each picture carries the day someone checked it against the public docs; a test
 * fails once that day is more than MAX_AGE_DAYS old (freshness.ts), so a changed screen is looked at again.
 */
import type { Source } from "./kit/format.ts";

export interface Picture {
  readonly id: string;
  /** What it shows, for the line above the screen. */
  readonly what: string;
  /** Whose screen it is. */
  readonly owner: "Tailscale" | "Apple" | "GitHub" | "iOS, for ro" | "macOS, for ro";
  readonly frame: "desk" | "phone";
  /** YYYY-MM-DD. */
  readonly checkedOn: string;
  readonly sources: readonly Source[];
}

const ON = "2026-12-22";

const TS_MAC: Source = { title: "Tailscale docs: Install Tailscale on macOS (last validated 5 January 2026)", url: "https://tailscale.com/kb/1016/install-macos", checkedOn: ON };
const TS_IOS: Source = { title: "Tailscale docs: Install Tailscale on iOS (last validated 21 February 2025)", url: "https://tailscale.com/kb/1020/install-ios", checkedOn: ON };
const TS_SSO: Source = { title: "Tailscale docs: Supported identity providers (last validated 5 January 2026)", url: "https://tailscale.com/kb/1013/sso-providers", checkedOn: ON };
const TS_IPS: Source = { title: "Tailscale docs: What are these 100.x.y.z addresses? (last validated 12 January 2026)", url: "https://tailscale.com/kb/1015/100.x-addresses", checkedOn: ON };
const TS_DNS: Source = { title: "Tailscale docs: MagicDNS (last validated 5 January 2026)", url: "https://tailscale.com/kb/1081/magicdns", checkedOn: ON };
const TESTFLIGHT: Source = { title: "Apple: TestFlight (no date on the page)", url: "https://testflight.apple.com/", checkedOn: ON };
const QR: Source = { title: "Apple iPhone User Guide: Scan a QR code with your iPhone camera (no date on the page)", url: "https://support.apple.com/guide/iphone/scan-a-qr-code-iphe8bda8762/ios", checkedOn: ON };
const VPN: Source = { title: "Apple Platform Support: VPN settings on iPhone and iPad (no date on the page)", url: "https://support.apple.com/en-gb/guide/platform-support/sup7e57396ba/26/web/26", checkedOn: ON };

const SCREENSHOT: Source = { title: "Apple iPhone User Guide: Take a screenshot on iPhone (no date on the page)", url: "https://support.apple.com/guide/iphone/take-a-screenshot-iphc872c0115/ios", checkedOn: ON };
const GH_NEW_ISSUE: Source = { title: "GitHub Docs: Creating an issue, from a URL query (no date on the page)", url: "https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/creating-an-issue", checkedOn: ON };
const GH_ATTACH: Source = { title: "GitHub Docs: Attaching files (no date on the page)", url: "https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/attaching-files", checkedOn: ON };
const RO_FORM: Source = { title: "ro's issue form for a fault, the one the report fills", url: "https://github.com/hylla-io/ro/blob/main/.github/ISSUE_TEMPLATE/bug_report.yml", checkedOn: ON };
const RO_COPY: Source = { title: "ro's site: Copy links without tracking codes", url: "https://ro.hylla.io/protection.html#copy-links", checkedOn: ON };
const RO_ADDRESSES: Source = { title: "ro's site: Privacy, what ro keeps (Addresses)", url: "https://ro.hylla.io/privacy.html", checkedOn: ON };

export const SOURCES = { TS_MAC, TS_IOS, TS_SSO, TS_IPS, TS_DNS, TESTFLIGHT, QR, VPN, SCREENSHOT, GH_NEW_ISSUE, GH_ATTACH, RO_FORM, RO_COPY, RO_ADDRESSES } as const;

export const PICTURES: readonly Picture[] = [
  { id: "testflight-ro", what: "TestFlight, with ro", owner: "Apple", frame: "phone", checkedOn: ON, sources: [TESTFLIGHT] },
  { id: "tailscale-sign-in", what: "Tailscale's sign-in page", owner: "Tailscale", frame: "desk", checkedOn: ON, sources: [TS_MAC, TS_SSO] },
  { id: "app-store-tailscale", what: "The App Store, Tailscale's page", owner: "Apple", frame: "phone", checkedOn: ON, sources: [TS_IOS] },
  { id: "tailscale-vpn-alert", what: "Tailscale asks to add a VPN configuration", owner: "Apple", frame: "phone", checkedOn: ON, sources: [TS_IOS] },
  { id: "tailscale-machines", what: "Tailscale's admin page, Machines", owner: "Tailscale", frame: "desk", checkedOn: ON, sources: [TS_IPS, TS_DNS] },
  { id: "iphone-camera", what: "The Camera app, then ro's question", owner: "iOS, for ro", frame: "phone", checkedOn: ON, sources: [QR] },
  { id: "ios-vpn-settings", what: "Settings › General › VPN & Device Management", owner: "Apple", frame: "phone", checkedOn: ON, sources: [VPN] },
  { id: "ro-tab-menu", what: "ro's menu for a tab", owner: "macOS, for ro", frame: "desk", checkedOn: ON, sources: [RO_COPY] },
  { id: "github-new-issue", what: "GitHub's page for a new issue, filled in by ro", owner: "GitHub", frame: "desk", checkedOn: ON, sources: [GH_NEW_ISSUE, GH_ATTACH, RO_FORM] },
  { id: "shop-address-form", what: "A shop's form, with ro's Fill Address button", owner: "macOS, for ro", frame: "desk", checkedOn: ON, sources: [RO_ADDRESSES] },
];

export function pictureById(id: string): Picture {
  const p = PICTURES.find((x) => x.id === id);
  if (p === undefined) throw new Error("tutorials: no picture " + id);
  return p;
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** "22 December 2026" for 2026-12-22: how a date is written for a person, on screen and on the site. */
export function longDate(day: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (m === null) throw new Error("tutorials: not a day: " + day);
  return Number(m[3]) + " " + MONTHS[Number(m[2]) - 1] + " " + m[1];
}
