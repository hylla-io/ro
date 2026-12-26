/**
 * What the stage's pages share: the made-up names, the pairing link, and the messages the Mac's fake and the phone's
 * stand-in send each other, as the two devices would over Tailscale. Runs in the browser.
 */
export const BUS = "ro-tutorial";

export type BusMessage =
  /** ro's question "Pair with your Mac?" was answered Pair on the phone (the drawn Camera page). */
  | { readonly kind: "open-link" }
  /** The phone asked the Mac to link, with the six digits. */
  | { readonly kind: "phone-asks" }
  /** The Mac approved the phone. */
  | { readonly kind: "mac-approved" }
  /** The phone synced with the Mac. */
  | { readonly kind: "phone-synced" };

/** Made-up names only: never a real person's Mac, tailnet or address. */
export const NAMES = {
  mac: "my-mac",
  macHost: "my-mac.example.ts.net",
  macIp: "100.64.0.1",
  phone: "my-iphone",
  phoneIp: "100.64.0.2",
  tailnet: "example.ts.net",
  laptop: "my-laptop",
  laptopHost: "my-laptop.example.ts.net",
} as const;

/**
 * Recovery codes of the right shape (crates/hushall-auth/src/code.rs: 14 groups of four, no I, L, O or U), plainly made
 * up: their last letters are no check of the rest, so ro refuses them. The first, and the one that replaces it.
 */
export const RECOVERY_CODE = "FAKE C0DE 2M7X 9QTR H4WB 6ZKP 3VNE 8JDS 5YGA T1RC 7PXM KB40 FAKE C0DE";
export const NEW_RECOVERY_CODE = "FAKE NEW1 C0DE 5HTR 8WQB 2ZPK 6NVE 4SJD 9AGY C7R1 M3XP 0K8B FAKE NEW1";

/** The six digits both screens show; the same example the sync page uses. */
export const CODE = "472 915";

/** A pairing link of the right shape. Its secret is made up: it pairs nothing. */
export const LINK = "ro-sync://pair?v=1&mac=m1&device=dev-iphone&host=" + NAMES.macHost + "&ips=" + NAMES.macIp + "&port=47821&secret=made-up-for-a-tutorial-not-a-secret";

export function send(message: BusMessage): void {
  const channel = new BroadcastChannel(BUS);
  channel.postMessage(message);
  channel.close();
}

export function listen(handler: (message: BusMessage) => void): void {
  new BroadcastChannel(BUS).onmessage = (event: MessageEvent<BusMessage>) => handler(event.data);
}
