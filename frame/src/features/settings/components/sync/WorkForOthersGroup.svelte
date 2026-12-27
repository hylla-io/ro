<script lang="ts">
  import { onMount } from "svelte";
  import * as m from "$shared/i18n/messages";
  import {
    commands,
    type AskerHere,
    type RunHere,
    type RunHereState,
    type TakesWork,
    type WorkForOthers,
  } from "$shared/ipc/bindings";
  import { costText, moneyText, whenText } from "$shared/lib/run-cost";
  import { deviceName, deviceTitle } from "$shared/lib/shown-name";
  import { everyWhileVisible } from "$shared/lib/visible-interval";
  import SettingsGroup from "$shared/ui/SettingsGroup";

  /*
   * Your devices › what this computer does for the group's others: who asked,
   * what runs now, and the money of the day against its limit. Only the first
   * computer does such work. The switch that lets a computer start it is in the
   * group above, and is the one way to stop it here.
   */
  let { changes = 0 }: { /** Counts what the group above changed. */ changes?: number } = $props();

  let work = $state.raw<WorkForOthers | null>(null);
  let epoch = 0;

  async function read() {
    const at = ++epoch;
    const next = await commands.agentRunsForOthers().catch(() => null);
    if (next && at === epoch) work = next;
  }
  $effect(() => {
    void changes;
    void read();
  });

  const runsNow = (asker: AskerHere) => asker.runs.some((run) => run.state === "running");
  const PACE = 5000;
  onMount(() => {
    const reread = () => void read();
    window.addEventListener("focus", reread);
    const stop = everyWhileVisible(PACE, () => {
      if (work?.shows) reread();
    });
    return () => {
      ++epoch;
      window.removeEventListener("focus", reread);
      stop();
    };
  });

  const TAKES: Record<TakesWork, () => string> = {
    taking: () => "",
    no_ai: m.agent_for_others_off_ai,
    no_work: m.agent_for_others_off_work,
    no_sync: m.agent_for_others_off_sync,
    no_model: m.agent_for_others_off_model,
    proxy: m.agent_for_others_off_proxy,
    not_this_mac: m.agent_for_others_off_mac,
    not_ready: m.agent_for_others_off_ready,
    not_open: m.agent_for_others_off_open,
  };
  const STATES: Record<RunHereState, () => string> = {
    running: m.agent_run_short_working,
    done: m.agent_for_others_done,
    failed: m.agent_for_others_failed,
    stopped: m.agent_for_others_stopped,
    refused: m.agent_for_others_refused,
  };

  const unnamed = (asker: AskerHere) =>
    asker.belongs ? m.agent_work_unnamed() : m.agent_for_others_gone();
  const nameOf = (asker: AskerHere) => deviceName(asker.name, unnamed(asker));

  /** What a run cost here; nothing for one that never started. */
  function costOf(run: RunHere): string {
    if (run.state === "refused") return "";
    if (run.cost.kind === "counted")
      return m.agent_for_others_cost({ amount: moneyText(run.cost.micro_usd) });
    return costText(run.cost, "");
  }

  const nothing = $derived(
    !!work?.known && work.computers.every((asker) => asker.runs.length === 0),
  );
  const standing = $derived(
    work
      ? [TAKES[work.state](), work.known ? "" : m.agent_for_others_unknown()]
          .filter(Boolean)
          .join(" ")
      : "",
  );
  /** Said when it changes: who is worked for now. */
  const now = $derived(
    (work?.computers ?? [])
      .filter(runsNow)
      .map((asker) => m.agent_for_others_running({ name: nameOf(asker) }))
      .join(" "),
  );
</script>

{#if work?.shows}
  <SettingsGroup title={m.agent_for_others_title()} description={m.agent_for_others_note()}>
    <!-- Always here, so a change is heard; the rows show the same to the eye. -->
    <p class="sr-only" role="status">{now}</p>
    <p class={["line", { empty: !standing }]} role="status">{standing}</p>
    {#if nothing}<p class="line muted">{m.agent_for_others_none()}</p>{/if}
    {#each work.computers as asker (asker.id)}
      {const name = $derived(nameOf(asker))}
      <div class="asker">
        <h3>{deviceTitle(asker.name, unnamed(asker))}</h3>
        {#if runsNow(asker)}<p>{m.agent_for_others_running({ name })}</p>{/if}
        <!-- Without all the records, no sum is right, not even zero, and no list is whole. -->
        {#if work.known}<p class="muted">
            {m.agent_for_others_today({
              spent: moneyText(asker.spent),
              limit: moneyText(asker.limit),
              count: String(asker.starts),
              max: String(asker.max_starts),
            })}
            {#if asker.set_aside}{m.agent_for_others_aside({
                amount: moneyText(asker.set_aside),
              })}{/if}
          </p>{/if}
        {#if work.known && asker.runs.length}
          <ul>
            {#each asker.runs as run, at (at)}
              <li>
                <span>{whenText(run.asked_at)}</span>
                <span>{STATES[run.state]()}</span>
                <span>{costOf(run)}</span>
              </li>
            {/each}
          </ul>
        {/if}
        {#if asker.allowed && asker.belongs}<p class="muted">
            {m.agent_for_others_off_how({ name })}
          </p>{/if}
      </div>
    {/each}
  </SettingsGroup>
{/if}

<style>
  .asker {
    padding: 12px 18px 14px;
  }

  .asker + .asker,
  .line:not(.empty) + .asker {
    border-block-start: 1px solid var(--color-border);
  }

  h3 {
    margin: 0;
    overflow: hidden;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 500;
    line-height: 19px;
    text-overflow: ellipsis;
  }

  p {
    margin: 2px 0 0;
    color: var(--color-text);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .line {
    margin: 0;
    padding: 12px 18px;
  }

  .empty {
    padding: 0;
  }

  .muted {
    color: var(--color-muted);
  }

  ul {
    margin: 8px 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: grid;
    grid-template-columns: minmax(110px, auto) minmax(90px, auto) minmax(0, 1fr);
    gap: 12px;
    padding-block: 3px;
    color: var(--color-text);
    font-size: var(--text-label);
    font-variant-numeric: tabular-nums;
    line-height: 1.5;
  }

  li span::first-letter {
    text-transform: uppercase;
  }
</style>
