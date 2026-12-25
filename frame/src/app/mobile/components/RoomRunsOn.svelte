<script lang="ts">
  import { copy } from "../copy";
  import type { RoomRunsOn } from "../ipc";

  /*
   * Which computer runs the room's agent work, as the Mac said. Shown only:
   * a phone keeps no household of its own yet, so the choice is made in the
   * room's settings on a computer.
   */
  let { runs }: { runs: RoomRunsOn } = $props();

  const uid = $props.id();
  const KINDS: Record<string, string> = { mac: "Mac", windows: "Windows", linux: "Linux" };
  // A name the Mac did not give is said as a claim.
  const claimed = $derived(new Set(runs.claimed ?? []));
  const device = (name: string) => (claimed.has(name) ? copy.claimedDevice(name) : name);
  const on = $derived(device(runs.on));
  const ifOff = $derived(copy.runsOnIfOff(on, runs.fallback, (runs.order ?? []).map(device)));
  const holders = $derived((runs.keys_on ?? []).map(device));
  const keys = $derived.by(() => {
    if (runs.keys_state === "ended") return copy.keysEnded;
    if (runs.keys_state === "unnamed") return copy.keysUnnamed(holders);
    if (!runs.keys) return null;
    const set = claimed.has(runs.keys) ? copy.claimedSet(runs.keys) : runs.keys;
    return runs.keys_state === "holder-unnamed"
      ? copy.keysHolderUnnamed(set)
      : copy.keysOf(set, holders);
  });
</script>

<section class="runs" aria-labelledby={`${uid}-title`}>
  <h3 id={`${uid}-title`}>{copy.agentWork}</h3>
  <p class="value">{copy.runsOn(on, runs.kind ? (KINDS[runs.kind] ?? null) : null)}</p>
  {#if ifOff}<p class="value">{ifOff}</p>{/if}
  {#if keys}<p class="value">{keys}</p>{/if}
  <p class="help">{copy.runsOnLater} {copy.runsOnHelp}</p>
</section>

<style>
  .runs {
    display: grid;
    gap: 6px;
  }

  h3 {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 600;
  }

  .value {
    margin: 0;
    color: var(--color-text);
    font-size: 1rem;
  }

  .help {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 450;
  }
</style>
