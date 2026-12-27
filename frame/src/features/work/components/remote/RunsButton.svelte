<script lang="ts">
  import { onMount } from "svelte";
  import { agentRuns, placeParts, RunNews, runText } from "$domain/agent-runs";
  import Icon from "$shared/ui/Icon";
  import ComputerIcon from "@hugeicons/core-free-icons/ComputerIcon";

  /** The way to the work that was sent to the first computer; it says where the
   *  newest of it stands, and says each change aloud once. */
  let {
    open = false,
    told = null,
    onopen,
  }: {
    open?: boolean;
    /** A run the ask bar speaks for. */
    told?: string | null;
    onopen: (run: string | null) => void;
  } = $props();

  onMount(() => agentRuns.watch());

  const news = new RunNews();
  let said = $state("");
  let button = $state<HTMLButtonElement>();
  $effect(() => {
    const changed = news.next(agentRuns.runs).filter((run) => run.run !== told);
    // The sheet speaks for itself while it is open.
    if (open) said = "";
    else if (changed.length) said = changed.map(runText).join(" ");
  });

  const MOVING = ["no_word_yet", "working", "stopping", "fetching"];
  const shown = $derived(
    agentRuns.runs.find((run) => MOVING.includes(run.phase)) ?? agentRuns.runs[0],
  );
</script>

{#if shown}
  {const { before, state: stands, after } = $derived(placeParts(shown))}
  <button
    type="button"
    class="runs-button"
    bind:this={button}
    aria-haspopup="dialog"
    onclick={() => {
      // WebKit does not focus a clicked button; the sheet returns the focus here.
      button?.focus({ preventScroll: true });
      onopen(agentRuns.runs.length === 1 ? shown.run : null);
    }}
  >
    <Icon icon={ComputerIcon} size={15} strokeWidth={1.6} />
    <!-- A long name is cut short; where the work stands is not. -->
    <span class="place">
      <span class="name">{before}</span><span class="stands">{stands}</span><span class="name">
        {after}
      </span>
    </span>
  </button>
{/if}
<p class="sr-only" role="status">{said}</p>

<style>
  .runs-button {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 7px;
    box-sizing: border-box;
    max-inline-size: 280px;
    block-size: 28px;
    padding-inline: 10px 12px;
    border: 0;
    border-radius: var(--radius-capsule);
    background: var(--color-control);
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-label);
    cursor: default;
    pointer-events: auto;
  }

  .runs-button:hover {
    background: var(--color-control-hover);
  }

  .runs-button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .place {
    display: flex;
    min-inline-size: 0;
    white-space: pre;
  }

  .name {
    min-inline-size: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .stands {
    flex: none;
  }

  @media (forced-colors: active) {
    .runs-button {
      border: 1px solid ButtonText;
    }
  }
</style>
