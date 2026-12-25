<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type { AgentComputer, AgentWorkStatus } from "$shared/ipc/bindings";
  import {
    agentWork,
    computerName,
    kindWord,
    moved,
    rowName,
    shows,
    stateWord,
  } from "$domain/agent-work";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import Switch from "$shared/ui/Switch";
  import ComputerIcon from "@hugeicons/core-free-icons/ComputerIcon";
  import { onMount, tick } from "svelte";

  /*
   * Your devices › agent work: the usual order a room falls back to, and on
   * each other computer whether it may start agent work on this one (once
   * allowed, it is allowed until turned off here) and whether this one sends
   * its own agent work there. Work goes only where both agree. Shown only
   * where there is more than one computer.
   */
  let status = $state.raw<AgentWorkStatus | null>(null);
  let said = $state("");
  let disposed = false;
  let epoch = 0;
  let chain: Promise<void> = Promise.resolve();
  const moveButtons: Record<string, HTMLButtonElement | undefined> = $state({});

  async function read() {
    const at = ++epoch;
    const next = await agentWork.status();
    if (!disposed && at === epoch && next) status = next;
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

  function send(change: () => Promise<AgentWorkStatus | null>) {
    ++epoch;
    chain = chain.then(async () => {
      const answered = await change();
      if (disposed) return;
      if (answered) status = answered;
      else await read();
    });
    return chain;
  }

  async function move(computer: AgentComputer, at: number, by: -1 | 1) {
    if (!status) return;
    const order = moved(
      status.computers.map((each) => each.id),
      at,
      by,
    );
    said = m.agent_work_moved({ name: computerName(computer), position: String(at + by + 1) });
    await send(() => agentWork.setUsual(order));
    await tick();
    const place = order.indexOf(computer.id);
    const up = place > 0;
    const down = place < order.length - 1;
    const key = by < 0 ? (up ? "up" : "down") : down ? "down" : "up";
    moveButtons[`${computer.id}-${key}`]?.focus();
  }

  const words = (computer: AgentComputer) =>
    [kindWord(computer.kind), stateWord(computer.state)].filter(Boolean).join(" · ");
</script>

{#if status && shows(status.computers)}
  <SettingsGroup title={m.agent_work_usual_title()} description={m.agent_work_usual_note()}>
    <ol class="order" aria-label={m.agent_work_usual_title()}>
      {#each status.computers as computer, at (computer.id)}
        {@const name = computerName(computer)}
        <li class="device-row">
          <span class="tile" aria-hidden="true">
            <Icon icon={ComputerIcon} size={17} strokeWidth={1.5} />
          </span>
          <div class="copy">
            <h3>{rowName(computer)}</h3>
            <p>{words(computer)}</p>
            {#if computer.state !== "this_computer"}
              <div class="allow">
                <span aria-hidden="true">{m.agent_work_allow()}</span>
                <Switch
                  label={m.agent_work_allow_label({ name })}
                  labelHidden
                  checked={computer.allowed}
                  onchange={(allowed) =>
                    void send(() => agentWork.setAllowed(computer.id, allowed))}
                />
              </div>
              <div class="allow">
                <span aria-hidden="true">{m.agent_work_send()}</span>
                <Switch
                  label={m.agent_work_send_label({ name })}
                  labelHidden
                  checked={computer.sends}
                  onchange={(sends) => void send(() => agentWork.setSends(computer.id, sends))}
                />
              </div>
            {/if}
          </div>
          <span class="moves">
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
              disabled={at === status.computers.length - 1}
              bind:ref={moveButtons[`${computer.id}-down`]}
              onclick={() => void move(computer, at, 1)}
            >
              {m.agent_work_move_down()}
            </Button>
          </span>
        </li>
      {/each}
    </ol>
    <p class="note">{m.agent_work_send_note()}</p>
    <p class="note">{m.agent_work_allow_note()}</p>
    <p class="sr-only" aria-live="polite">{said}</p>
    <!-- Always here, so the refusal is heard when it comes. -->
    <p class="note full" role="status">{status.full ? m.agent_work_full() : ""}</p>
    {#if status.failed && !status.full}<p class="error" role="alert">
        {m.agent_work_failed()}
      </p>{/if}
  </SettingsGroup>
{/if}

<style>
  .order {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .device-row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    box-sizing: border-box;
    min-height: var(--row-page);
    padding: 12px 18px 12px 14px;
  }

  .device-row + .device-row::before {
    content: "";
    position: absolute;
    inset-inline: 58px 0;
    top: 0;
    height: 1px;
    background: var(--color-border);
  }

  .tile {
    display: grid;
    flex: none;
    inline-size: 32px;
    block-size: 32px;
    border-radius: var(--radius-control);
    background: var(--color-fill);
    color: var(--color-text);
    place-items: center;
  }

  .copy {
    flex: 1;
    min-width: 0;
  }

  h3 {
    margin: 0;
    overflow: hidden;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 500;
    line-height: 19px;
    letter-spacing: -0.008em;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .copy p {
    margin: 2px 0 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .allow {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-block-start: 6px;
    color: var(--color-text);
    font-size: var(--text-label);
  }

  .moves {
    display: flex;
    flex: none;
    gap: 2px;
  }

  .note,
  .error {
    margin: 0;
    padding: 4px 18px 14px;
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .note {
    color: var(--color-muted);
  }

  .full {
    color: var(--color-text);
  }

  .full:empty {
    padding: 0;
  }

  .error {
    color: var(--color-danger);
  }
</style>
