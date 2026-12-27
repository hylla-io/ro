<script lang="ts">
  import { tick } from "svelte";
  import type { AgentRun } from "$shared/ipc/bindings";
  import {
    agentRuns,
    dayText,
    fixesOf,
    leftText,
    needsCare,
    outcomeText,
    runnerName,
    runText,
  } from "$domain/agent-runs";
  import { costText } from "$shared/lib/run-cost";
  import Button from "$shared/ui/Button";
  import * as m from "$shared/i18n/messages";
  import FoundText from "./FoundText.svelte";

  /** One piece of sent work: where it stands, what it cost, what can be done. */
  let {
    run,
    here,
    onsettings,
    onroom,
  }: {
    run: AgentRun;
    /** It came from the room that is open, whose settings can be opened. */
    here: boolean;
    onsettings: () => void;
    onroom: () => void;
  } = $props();

  const name = $derived(runnerName(run.name));
  const busy = $derived(agentRuns.busy.has(run.run));
  const outcome = $derived(agentRuns.outcomes.get(run.run));
  const fixes = $derived(run.reason ? fixesOf(run.reason) : []);
  const left = $derived(leftText(run));
  const readable = $derived(run.phase === "found" && run.room !== null);
  // Without the words there is nothing to try again; the reason says so already
  // when it is the run's own.
  const never = $derived(
    run.again.kind === "never" &&
      run.phase === "ended" &&
      run.may_let_go &&
      run.again.word !== run.reason?.word &&
      // Its result can still be had, which is what counts.
      run.reason?.word !== "result_damaged"
      ? run.again.word
      : null,
  );

  let sure = $state(false);
  let keep = $state<HTMLButtonElement>();
  let release = $state<HTMLButtonElement>();

  /** A result is gone for good, so letting it go is asked once more. */
  async function letGo() {
    if (busy) return;
    if (run.phase !== "found") return void agentRuns.letGo(run.run);
    sure = true;
    await tick();
    keep?.focus();
  }
  async function stay() {
    sure = false;
    await tick();
    release?.focus();
  }
</script>

<div class="detail">
  <p class={["state", { care: needsCare(run) }]}>{runText(run)}</p>
  {#if left}<p class="note">{left}</p>{/if}
  {#if never}<p class="note">
      {never === "text_gone" ? m.agent_run_text_gone() : m.agent_run_was_stopped()}
    </p>{/if}
  {#if outcome}<p class="state">{outcomeText(outcome, run)}</p>{/if}

  {#if readable}
    {#key run.run}<FoundText run={run.run} {name} />{/key}
  {:else if run.phase === "found"}
    <p class="note">{m.agent_run_other_room_note()}</p>
  {/if}

  <p class="note">{costText(run.cost, name)}</p>
  {#if run.phase === "found" && run.goes_at !== null}
    <p class="note">{m.agent_run_goes({ date: dayText(run.goes_at) })}</p>
  {/if}

  {#if sure}
    <div class="ask" role="group" aria-label={m.agent_run_let_go_ask()}>
      <p class="state">{m.agent_run_let_go_ask()}</p>
      <div class="actions">
        <Button size="compact" bind:ref={keep} onclick={() => void stay()}>
          {m.agent_run_let_go_no()}
        </Button>
        <Button
          size="compact"
          variant="danger"
          aria-disabled={busy || undefined}
          onclick={() => void agentRuns.letGo(run.run)}
        >
          {m.native_delete()}
        </Button>
      </div>
    </div>
  {:else}
    <div class="actions">
      {#if run.can_stop}<Button
          size="compact"
          aria-disabled={busy || undefined}
          onclick={() => void agentRuns.halt(run.run)}
        >
          {m.assist_stop()}
        </Button>{/if}
      {#if run.reason?.word === "result_damaged"}<Button
          size="compact"
          variant="primary"
          aria-disabled={busy || undefined}
          onclick={() => void agentRuns.fetchAgain(run.run)}
        >
          {m.agent_run_fetch()}
        </Button>
      {:else if run.phase === "ended" && run.again.kind === "now"}<Button
          size="compact"
          variant="primary"
          aria-disabled={busy || undefined}
          onclick={() => void agentRuns.again(run.run)}
        >
          {m.surface_retry()}
        </Button>{/if}
      {#if fixes.includes("settings")}<Button size="compact" onclick={onsettings}>
          {m.settings_title()}
        </Button>{/if}
      {#if here && fixes.includes("room")}<Button size="compact" onclick={onroom}>
          {m.native_edit_space_more()}
        </Button>{/if}
      {#if run.may_let_go}<Button
          size="compact"
          variant="ghost"
          bind:ref={release}
          aria-disabled={busy || undefined}
          onclick={() => void letGo()}
        >
          {m.agent_run_let_go()}
        </Button>{/if}
    </div>
  {/if}
</div>

<style>
  .detail {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  p {
    margin: 0;
    font-size: var(--text-label);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }

  .state {
    color: var(--color-text);
    font-size: var(--text-body);
  }

  /* Gold is for this alone: something may still go on, or a result is at risk.
     The words say it too. */
  .care {
    padding-inline-start: 12px;
    border-inline-start: 3px solid var(--color-warning);
  }

  .note {
    color: var(--color-muted);
  }

  .ask,
  .actions {
    display: flex;
    gap: 8px;
  }

  .ask {
    flex-direction: column;
  }

  .actions {
    flex-wrap: wrap;
    align-items: center;
  }

  .actions :global(.ui-button[aria-disabled="true"]) {
    opacity: 0.5;
  }
</style>
