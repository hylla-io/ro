/**
 * The seam for a real voice. Today every recording is narrated by the silent narrator (kit/narration.ts
 * fakeNarrator): silence as long as each sentence, with captions. A real voice costs money per sentence and waits
 * for the owner's yes. Once given, write voiceNarrator below as a Narrator (speak one sentence, join a step's
 * clips; Lära's tutorials/rost-voice.ts is the model), and run, in a shell where the key is set:
 *
 *   pnpm tutorials --voice openrouter:hexgrad/kokoro-82m:af_heart --narrate-only   (makes and caches each sentence once)
 *   pnpm tutorials --voice openrouter:hexgrad/kokoro-82m:af_heart                  (records with the voice inside)
 *
 * The key is read from the environment only, and only when a sentence is not in the cache yet (narrateAll).
 */
import type { Narrator } from "./kit/narration.ts";

/** The voice Lära's videos use; the one proposed for ro. */
export const PLANNED_VOICE = "openrouter:hexgrad/kokoro-82m:af_heart";

/** The environment variable a voice's provider needs, or null. Only its name: the value is never read here. */
export function keyVariableOf(voice: string): string | null {
  return voice.startsWith("openrouter:") ? "OPENROUTER_API_KEY" : null;
}

/** Whether the variable is set, as yes or no. */
export function keyIsSet(variable: string | null, env: Readonly<Record<string, string | undefined>>): boolean {
  return variable !== null && (env[variable] ?? "") !== "";
}

export async function voiceNarrator(voice: string): Promise<Narrator> {
  throw new Error(
    "No paid voice is wired into ro yet: it waits for the owner's yes. Asked for " + voice + ". Until then, run pnpm tutorials without --voice: silent narration with captions. See tutorials/voice.ts.",
  );
}
