import { tabs } from "$domain/tabs";
import { pageSite } from "./site-data";

/** A confirmation belongs to one profile, one web origin and the tab that
 *  shows it: only the store that tab uses forgets the site. */
type ClearRequest = { profile: string; origin: string; host: string; tab: string };

let request = $state.raw<ClearRequest | null>(null);

export const pending = () => request;

export function ask(url: string | null | undefined, tab: string | null | undefined): boolean {
  const profile = tabs.profile()?.id;
  const site = pageSite(url);
  if (!profile || !site || !tab) return false;
  request = { profile, tab, ...site };
  return true;
}

export function dismiss() {
  request = null;
}
