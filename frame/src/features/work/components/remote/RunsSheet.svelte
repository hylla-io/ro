<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { agentRuns, outcomeText, placeText, RunNews, runText } from "$domain/agent-runs";
  import type { AgentRun } from "$shared/ipc/bindings";
  import { whenText } from "$shared/lib/run-cost";
  import Button from "$shared/ui/Button";
  import * as m from "$shared/i18n/messages";
  import RunDetail from "./RunDetail.svelte";

  /** The work sent to the first computer: the list, or one piece of it. */
  let {
    start = null,
    room,
    onsettings,
    onroom,
  }: {
    /** The run to show first; the list without one. */
    start?: string | null;
    /** The name of the room that is open. */
    room: string;
    onsettings: () => void;
    onroom: () => void;
  } = $props();

  let selected = $state(untrack(() => start));
  const run = $derived(agentRuns.runs.find((each) => each.run === selected) ?? null);
  let sheet = $state<HTMLElement>();
  let heading = $state<HTMLElement>();
  const rows: Record<string, HTMLButtonElement | undefined> = $state({});

  onMount(() => agentRuns.watch());

  // One voice for the sheet. It says a change of the run in view, or of any run
  // while the list is; never what was there when it opened, nor a minute passed.
  // What a press came to is said when it is known, and not at each look after it.
  const news = new RunNews();
  let said = $state("");
  const outcome = $derived(selected === null ? undefined : agentRuns.outcomes.get(selected));
  let told = untrack(() => ({ run: selected, outcome }));
  $effect(() => {
    const changed = news.next(agentRuns.runs).filter((each) => !run || each.run === run.run);
    const before = told;
    told = { run: selected, outcome };
    if (before.run === selected && before.outcome !== outcome) {
      said = run && outcome ? outcomeText(outcome, run) : "";
      if (said) return;
    }
    if (changed.length)
      said = changed.map((each) => (run ? runText(each) : placeText(each))).join(" ");
  });

  // A button goes when the run moves on, also the one just pressed. The focus then
  // goes to the heading: lost, the next Tab would leave the open sheet.
  $effect.pre(() => {
    if (!run) return;
    const held = document.activeElement;
    if (!held || !sheet?.contains(held)) return;
    void tick().then(() => {
      if (!held.isConnected && document.activeElement === document.body) heading?.focus();
    });
  });

  // The run in view was let go or its week is over: the row that took its place
  // has the focus next, else the heading.
  let place = 0;
  $effect(() => {
    const at = agentRuns.runs.findIndex((each) => each.run === selected);
    if (at >= 0) place = at;
    else if (selected !== null) {
      selected = null;
      said = "";
      void tick().then(() => {
        const next = agentRuns.runs[Math.min(place, agentRuns.runs.length - 1)];
        (next ? rows[next.run] : heading)?.focus();
      });
    }
  });

  async function open(each: AgentRun) {
    said = "";
    selected = each.run;
    await tick();
    heading?.focus();
  }
  async function back() {
    const from = selected;
    said = "";
    selected = null;
    await tick();
    (from ? rows[from] : heading)?.focus();
  }

  const roomOf = (each: AgentRun) => each.room ?? m.agent_run_other_room();
</script>

<div class="sheet" bind:this={sheet}>
  <header>
    <h2 bind:this={heading} tabindex="-1">
      {run ? roomOf(run) : m.agent_run_title()}
    </h2>
    {#if run}<p>{whenText(run.asked_at)}</p>{/if}
  </header>
  <p class="sr-only" role="status">{said}</p>

  {#if run}
    <RunDetail {run} here={run.room === room} {onsettings} {onroom} />
    {#if agentRuns.runs.length > 1}
      <div class="back">
        <Button size="compact" variant="ghost" onclick={() => void back()}>
          {m.agent_run_all()}
        </Button>
      </div>
    {/if}
  {:else if agentRuns.runs.length}
    <ul>
      {#each agentRuns.runs as each (each.run)}
        <li>
          <button type="button" bind:this={rows[each.run]} onclick={() => void open(each)}>
            <span class="room">{roomOf(each)}</span>
            <span class="when">{whenText(each.asked_at)}</span>
            <span class="stand">{placeText(each)}</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="none">{m.agent_run_none()}</p>
  {/if}
</div>

<style>
  .sheet {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  /* Room for the sheet's own close button. */
  header {
    padding-inline-end: 40px;
  }

  /* Alone on its line a quiet button has no plate to stand on: its word lines up
     with the text above it. */
  .sheet :global(.ui-button[data-variant="ghost"]:first-child) {
    margin-inline-start: calc(-1 * var(--control-inset));
  }

  h2 {
    margin: 0;
    font-size: var(--text-page-title);
    font-weight: 600;
    line-height: 1.35;
    overflow-wrap: anywhere;
    outline: none;
  }

  h2:focus-visible {
    border-radius: var(--radius-inset);
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  header p,
  .none {
    margin: 2px 0 0;
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  ul {
    margin: 0 -10px;
    padding: 0;
    list-style: none;
  }

  li + li {
    border-block-start: 1px solid var(--color-border);
  }

  li button {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 2px 12px;
    box-sizing: border-box;
    inline-size: 100%;
    min-block-size: 44px;
    padding: 9px 10px;
    border: 0;
    border-radius: var(--radius-control);
    background: transparent;
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-body);
    text-align: start;
    cursor: default;
  }

  li button:hover {
    background: var(--color-fill-hover);
  }

  li button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
  }

  .room {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .when,
  .stand {
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  .stand {
    grid-column: 1 / -1;
  }
</style>
