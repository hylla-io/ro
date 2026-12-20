import * as profiles from "./profiles.svelte";
import { drawn } from "./avatar";

/**
 * The picture a profile's foot shows: only the one the profile chose, and
 * none in a private window. Call it during component initialisation.
 */
export function profileFace(options: { private?: () => boolean } = {}) {
  const face = $derived.by((): ReturnType<typeof drawn> | null => {
    if (options.private?.()) return null;
    const current = profiles.current();
    return current && current.avatar.revision > 0 ? drawn(current) : null;
  });
  return {
    get face() {
      return face;
    },
  };
}
