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
  const ifOff = $derived(copy.runsOnIfOff(runs.on, runs.fallback, runs.order ?? []));
</script>

<section class="runs" aria-labelledby={`${uid}-title`}>
  <h3 id={`${uid}-title`}>{copy.agentWork}</h3>
  <p class="value">{copy.runsOn(runs.on, runs.kind ? (KINDS[runs.kind] ?? null) : null)}</p>
  {#if ifOff}<p class="value">{ifOff}</p>{/if}
  {#if runs.keys}<p class="value">{copy.keysOf(runs.keys, runs.keys_on ?? [])}</p>{/if}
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
