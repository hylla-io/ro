/**
 * The starts of a sync pairing link: ro-sync, the one the Mac prints now,
 * and zephium-sync, from before the rename (keep it when names are changed
 * in bulk). Either is read, in any letter case.
 */
const PREFIXES = ["ro-sync://pair?", "zephium-sync://pair?"] as const;

/**
 * A quick shape check before the link goes to native, which validates it
 * for real. The link holds a secret, so it is never logged or echoed.
 */
export function isPairingLink(text: string): boolean {
  const link = text.trim();
  const prefix = PREFIXES.find((start) => link.toLowerCase().startsWith(start));
  if (!prefix || link.length > 4096) return false;
  const params = new URLSearchParams(link.slice(prefix.length));
  return !!params.get("secret") && !!(params.get("host") || params.get("ips"));
}
