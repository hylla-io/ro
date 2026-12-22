/** The start of a sync pairing link the Mac prints, read in any letter case. */
const PREFIXES = ["ro-sync://pair?"] as const;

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
