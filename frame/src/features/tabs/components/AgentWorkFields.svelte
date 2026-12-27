<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type { AgentComputer, AgentFallback, RoomAgentWork } from "$shared/ipc/bindings";
  import { standingText } from "$domain/key-sets";
  import {
    agentWork,
    computerName,
    keysEndedText,
    keysSuggestionWords,
    laterLine,
    moved,
    nowLine,
    rowText,
    shownRunner,
    shows,
    suggestionWords,
  } from "$domain/agent-work";
  import { setName } from "$shared/lib/shown-name";
  import Button from "$shared/ui/Button";
  import { onMount, tick } from "svelte";

  /*
   * A room's agent work: the computer that runs it and where it goes when
   * that computer is off. Shown only where there is more than one computer;
   * its keys also on a computer that is alone, when the room's key set ended.
   * Each choice is kept at once as a household record, so Escape in the
   * editor does not undo it, as with sign-ins.
   */
  let { space, fresh = false }: { space: string; fresh?: boolean } = $props();

  type FallbackKind = AgentFallback["kind"];
  const FALLBACKS: { kind: FallbackKind; label: () => string }[] = [
    { kind: "usual", label: m.agent_work_fallback_usual },
    { kind: "order", label: m.agent_work_fallback_order },
    { kind: "none", label: m.agent_work_fallback_none },
  ];

  const uid = $props.id();
  let room = $state.raw<RoomAgentWork | null>(null);
  let runner = $state<string | undefined>();
  let fallbackKind = $state<FallbackKind>("usual");
  // The room's key set by id; "" is this computer's keys; null is none yet,
  // while the one it had ended.
  let keyChoice = $state<string | null>("");
  // The room's key set ended while this showed: its choice stays in view.
  let keysEnded = $state(false);
  let failed = $state(false);
  // A move said aloud: where the computer is now.
  let said = $state("");
  let disposed = false;
  let epoch = 0;
  let chain: Promise<void> = Promise.resolve();
  const moveButtons: Record<string, HTMLButtonElement | undefined> = $state({});

  /** Shows what native holds, also after a change it refused. */
  function show(next: RoomAgentWork) {
    room = next;
    runner = shownRunner(next);
    fallbackKind = next.fallback.kind;
    keyChoice = next.key_sets.some((set) => set.id === next.key_set) ? (next.key_set ?? "") : "";
    if (next.keys_ended) {
      keyChoice = null;
      keysEnded = true;
    }
  }

  async function read() {
    const at = ++epoch;
    const next = await agentWork.room(space);
    if (!disposed && at === epoch && next) show(next);
  }

  onMount(() => {
    void read();
    const reread = () => void read();
    window.addEventListener("focus", reread);
    return () => {
      disposed = true;
      window.removeEventListener("focus", reread);
    };
  });

  const ordered = $derived(room?.fallback.kind === "order" ? room.fallback.order : []);
  const others = $derived((room?.computers ?? []).filter((computer) => computer.id !== runner));
  // The computers to try: the ones the order names, in its order, then the rest.
  const rows = $derived([
    ...ordered.flatMap((id) => others.filter((computer) => computer.id === id)),
    ...others.filter((computer) => !ordered.includes(computer.id)),
  ]);
  const runnerName = $derived(
    computerName(room?.computers.find((computer) => computer.id === runner)),
  );
  const later = $derived(room ? laterLine(room) : null);
  const suggested = $derived(room ? suggestionWords(room) : null);
  const suggestedKeys = $derived(room ? keysSuggestionWords(room) : null);
  const keyRadios: Record<string, HTMLInputElement | undefined> = $state({});
  const runnerRadios: Record<string, HTMLInputElement | undefined> = $state({});

  /** Changes go one after another, each from what native answered last. */
  function send(next: string, fallback: AgentFallback) {
    ++epoch;
    chain = chain.then(async () => {
      const answered = await agentWork.setRoom(space, next, fallback);
      if (disposed) return;
      failed = !answered || answered.failed;
      if (answered) show(answered);
      else await read();
    });
    return chain;
  }

  /** Takes another computer's choice, as if picked here; then the focus goes
   *  to the computer it chose, since its button is gone. */
  async function takeSuggestion() {
    const suggestion = room?.suggestion;
    if (!suggestion) return;
    await send(suggestion.runner, suggestion.fallback);
    await tick();
    (runnerRadios[runner ?? ""] ?? runnerRadios[suggestion.runner])?.focus();
  }

  function pickRunner(id: string) {
    const fallback: AgentFallback =
      room?.fallback.kind === "order"
        ? { kind: "order", order: room.fallback.order.filter((each) => each !== id) }
        : (room?.fallback ?? { kind: "usual" });
    void send(id, fallback);
  }

  /** The room's key set; null: this computer's keys. Kept at once. */
  function pickKeys(set: string | null) {
    ++epoch;
    chain = chain.then(async () => {
      const answered = await agentWork.setRoomKeys(space, set);
      if (disposed) return;
      failed = !answered || answered.failed;
      if (answered) show(answered);
      else await read();
    });
  }

  /** Takes another computer's key set, as if picked here. */
  async function takeKeys() {
    const suggestion = room?.keys_suggestion;
    if (!suggestion) return;
    pickKeys(suggestion.set);
    await chain;
    await tick();
    keyRadios[keyChoice ?? ""]?.focus();
  }

  const endedText = $derived(room ? keysEndedText(room) : null);
  const many = $derived(shows(room?.computers));
  const chosenSet = $derived(room?.key_sets.find((set) => set.id === keyChoice) ?? null);

  function pickFallback(kind: FallbackKind) {
    if (!runner) return;
    void send(
      runner,
      kind === "order" ? { kind, order: others.map((computer) => computer.id) } : { kind },
    );
  }

  function toggle(id: string, on: boolean) {
    if (!runner) return;
    const order = on ? [...ordered, id] : ordered.filter((each) => each !== id);
    void send(runner, { kind: "order", order });
  }

  async function move(computer: AgentComputer, at: number, by: -1 | 1) {
    if (!runner) return;
    const order = moved(ordered, at, by);
    said = m.agent_work_moved({ name: computerName(computer), position: String(at + by + 1) });
    await send(runner, { kind: "order", order });
    await tick();
    // The row moved: the focus stays on its button, or the other one at an end.
    const place = order.indexOf(computer.id);
    const up = place > 0;
    const down = place < order.length - 1;
    const key = by < 0 ? (up ? "up" : "down") : down ? "down" : "up";
    moveButtons[`${computer.id}-${key}`]?.focus();
  }
</script>

{#if room && (many || keysEnded)}
  <section class="agent" aria-labelledby={`${uid}-title`}>
    <h3 id={`${uid}-title`} class="agent-title">
      {fresh && !room.runner ? m.agent_work_setup_question() : m.agent_work_title()}
    </h3>

    {#if many}<fieldset class="choices">
        <legend class="group-head">{m.agent_work_runs_on()}</legend>
        {#each room.computers as computer (computer.id)}
          <label class="choice">
            <input
              type="radio"
              name={`${uid}-runner`}
              value={computer.id}
              bind:group={runner}
              bind:this={runnerRadios[computer.id]}
              onchange={() => pickRunner(computer.id)}
            />
            <span>{rowText(computer)}</span>
          </label>
        {/each}
      </fieldset>

      {#if suggested}
        <div class="suggestion">
          <p class="group-help">{suggested.line}</p>
          <Button
            size="compact"
            variant="ghost"
            aria-label={suggested.label}
            onclick={() => void takeSuggestion()}
          >
            {m.agent_work_use_suggestion()}
          </Button>
        </div>
      {/if}

      <fieldset class="choices">
        <legend class="group-head">{m.agent_work_if_off({ name: runnerName })}</legend>
        {#each FALLBACKS as option (option.kind)}
          <label class="choice">
            <input
              type="radio"
              name={`${uid}-fallback`}
              value={option.kind}
              bind:group={fallbackKind}
              onchange={() => pickFallback(option.kind)}
            />
            <span>{option.label()}</span>
          </label>
        {/each}
      </fieldset>

      {#if fallbackKind === "order"}
        <ol class="order" aria-label={m.agent_work_fallback_order()}>
          {#each rows as computer (computer.id)}
            {const at = $derived(ordered.indexOf(computer.id))}
            {const name = $derived(computerName(computer))}
            <li class="order-row">
              <label class="choice">
                <input
                  type="checkbox"
                  checked={at >= 0}
                  onchange={(event) => toggle(computer.id, event.currentTarget.checked)}
                />
                <span>{m.agent_work_try({ name })}</span>
              </label>
              {#if at >= 0}
                <span class="order-moves">
                  <Button
                    size="compact"
                    variant="ghost"
                    aria-label={m.agent_work_move_up_label({ name })}
                    disabled={at === 0}
                    bind:ref={moveButtons[`${computer.id}-up`]}
                    onclick={() => void move(computer, at, -1)}
                  >
                    {m.agent_work_move_up()}
                  </Button>
                  <Button
                    size="compact"
                    variant="ghost"
                    aria-label={m.agent_work_move_down_label({ name })}
                    disabled={at === ordered.length - 1}
                    bind:ref={moveButtons[`${computer.id}-down`]}
                    onclick={() => void move(computer, at, 1)}
                  >
                    {m.agent_work_move_down()}
                  </Button>
                </span>
              {/if}
            </li>
          {/each}
        </ol>
      {/if}{/if}

    {#if room.key_sets.length > 0 || keysEnded}
      <!-- Always here with the choice, so the reason is heard when it comes. -->
      <p id={`${uid}-keys-ended`} class="agent-now" aria-live="polite">{endedText ?? ""}</p>
      <fieldset class="choices" aria-describedby={endedText ? `${uid}-keys-ended` : undefined}>
        <legend class="group-head">{m.agent_work_keys()}</legend>
        <label class="choice">
          <input
            type="radio"
            name={`${uid}-keys`}
            value=""
            bind:group={keyChoice}
            bind:this={keyRadios[""]}
            onchange={() => pickKeys(null)}
          />
          <span>{m.agent_work_keys_this()}</span>
        </label>
        {#each room.key_sets as set (set.id)}
          <label class="choice">
            <input
              type="radio"
              name={`${uid}-keys`}
              value={set.id}
              bind:group={keyChoice}
              bind:this={keyRadios[set.id]}
              onchange={() => pickKeys(set.id)}
            />
            <span>{setName(set.name)}</span>
          </label>
        {/each}
      </fieldset>
      {#if suggestedKeys}
        <div class="suggestion">
          <p class="group-help">{suggestedKeys.line}</p>
          <Button
            size="compact"
            variant="ghost"
            aria-label={suggestedKeys.label}
            onclick={() => void takeKeys()}
          >
            {m.agent_work_use_suggestion()}
          </Button>
        </div>
      {/if}
      <!-- Always here, so the refusal is heard when it comes. -->
      <p class="group-help" aria-live="polite">
        {room.rooms_full === null
          ? ""
          : m.agent_work_rooms_full({ count: String(room.rooms_full) })}
      </p>
      {#if chosenSet}
        <p class="group-help" aria-live="polite">
          {m.agent_work_keys_line({
            set: setName(chosenSet.name),
            standing: standingText(chosenSet.standing),
          })}
          {m.agent_work_keys_later()}
        </p>
      {:else if endedText}
        <p class="group-help">{m.agent_work_keys_later()}</p>
      {/if}
    {:else}
      <p class="group-help">{m.agent_work_keys_only_this()}</p>
    {/if}

    <p class="agent-now" aria-live="polite">{nowLine(room)}</p>
    {#if later}<p class="group-help">{later}</p>{/if}
    <p class="sr-only" aria-live="polite">{said}</p>
    <!-- Always here, so the refusal is heard when it comes. -->
    <p class="group-help" role="status">{room.full ? m.agent_work_full() : ""}</p>
    {#if failed && room.rooms_full === null && !room.full}<p class="agent-error" role="alert">
        {m.agent_work_failed()}
      </p>{/if}
  </section>
{/if}

<style>
  .agent {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .agent-title,
  .group-head {
    min-height: 20px;
    margin: 0;
    padding-inline: 2px;
    color: var(--color-faint);
    font-size: var(--text-caption);
    font-weight: 550;
    letter-spacing: 0.01em;
  }

  .agent-title {
    display: flex;
    align-items: center;
    color: var(--color-muted);
  }

  .choices {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    padding-inline: 4px;
    border-radius: var(--radius-inset);
    color: var(--color-text);
    font-size: var(--text-label);
  }

  .choice:hover {
    background: var(--row-hover);
  }

  .choice input {
    flex: none;
    margin: 0;
    accent-color: var(--color-text);
  }

  .choice input:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .order {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0 0 0 24px;
    list-style: none;
  }

  .order-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    min-height: 28px;
  }

  .order-moves {
    display: flex;
    gap: 2px;
  }

  .agent-now {
    margin: 0;
    padding-inline: 2px;
    color: var(--color-text);
    font-size: var(--text-label);
    line-height: 1.45;
  }

  .group-help {
    margin: 0;
    padding-inline: 2px;
    color: var(--color-muted);
    font-size: var(--text-caption);
    line-height: 1.45;
  }

  .suggestion {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
  }

  .suggestion .group-help {
    flex: 1 1 12rem;
  }

  .agent-error {
    margin: 0;
    color: var(--color-danger);
    font-size: var(--text-label);
  }

  @media (forced-colors: active) {
    .choice input {
      accent-color: auto;
    }
  }
</style>
