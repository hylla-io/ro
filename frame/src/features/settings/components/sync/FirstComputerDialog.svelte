<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import {
    commands,
    type SyncFirstCheck,
    type SyncFirstDone,
    type SyncMovePlan,
    type SyncStanding,
  } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import { deviceTitle } from "$shared/lib/shown-name";
  import Button from "$shared/ui/Button";
  import Checkbox from "$shared/ui/Checkbox";
  import AccountDialog from "../account/AccountDialog.svelte";
  import { dayIn, refusalWords } from "../../lib/recovery-code";
  import { agoIn, kindLabel } from "../../lib/sync";
  import CodeField from "./CodeField.svelte";

  let {
    open = $bindable(false),
    onmoved,
    onshowcode,
  }: {
    open?: boolean;
    /** This computer is first now: the page should read it again. */
    onmoved: () => void;
    /** The move made a new code, which waits to be saved: show it. */
    onshowcode: () => void;
  } = $props();

  // code (typed, checked; nothing is signed) → keep (the person says which
  // devices stay) → done (this computer is first).
  type Step = "code" | "keep" | "done";
  const STEPS = 2;
  let step = $state<Step>("code");
  // The code opens the whole group: it goes with the dialog.
  let typed = $state("");
  let plan = $state.raw<SyncMovePlan | null>(null);
  let keep = $state.raw<string[]>([]);
  let keptAny = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let now = $state(0);
  let heading = $state<HTMLElement | undefined>();
  let field = $state<CodeField | undefined>();

  $effect(() => {
    if (open) untrack(() => void show("code"));
    else untrack(forget);
  });

  onDestroy(forget);

  function forget() {
    step = "code";
    typed = "";
    plan = null;
    keep = [];
    keptAny = false;
    error = null;
  }

  /** Focus goes to the step's heading, so a screen reader reads what is new. */
  async function show(next: Step) {
    step = next;
    await tick();
    heading?.focus();
  }

  /** The code did nothing: back to its field, with the reason. */
  async function refuse(reason: string) {
    step = "code";
    plan = null;
    keep = [];
    error = reason;
    await tick();
    field?.focus();
  }

  async function check() {
    if (busy || !typed.trim()) return;
    busy = true;
    error = null;
    const result = await commands
      .syncFirstCheck(typed)
      .catch((): SyncFirstCheck => ({ kind: "failed" }));
    busy = false;
    if (result.kind === "refused") return refuse(refusalWords(result.reason));
    if (result.kind === "failed") return refuse(m.sync_move_check_failed());
    now = Date.now() / 1000;
    plan = result.plan;
    keep = [];
    await show("keep");
  }

  async function confirm() {
    if (busy || !plan) return;
    busy = true;
    error = null;
    const shown = plan.devices.map((device) => device.id);
    const result = await commands
      .syncFirstConfirm(typed, keep, shown)
      .catch((): SyncFirstDone => ({ kind: "failed" }));
    busy = false;
    if (result.kind === "refused") return refuse(refusalWords(result.reason));
    if (result.kind === "failed") {
      error = m.sync_move_failed();
      return;
    }
    if (result.kind === "changed") {
      // What is new starts unchosen; a device still there keeps its choice.
      const before = keep;
      now = Date.now() / 1000;
      plan = result.plan;
      keep = ids(result.plan).filter((id) => before.includes(id));
      error = m.sync_move_changed();
      await show("keep");
      return;
    }
    keptAny = keep.length > 0;
    plan = null;
    onmoved();
    await show("done");
  }

  function showCode() {
    open = false;
    onshowcode();
  }

  const ids = (of: SyncMovePlan) => of.devices.map((device) => device.id);
  /** One it hears of only now, or whose name another has, may be a thief's. */
  const flagged = (device: SyncStanding) => !device.local_only && (device.new || device.same_name);
  const lists = $derived({
    known: (plan?.devices ?? []).filter((device) => !device.local_only && !flagged(device)),
    flagged: (plan?.devices ?? []).filter(flagged),
    local: (plan?.devices ?? []).filter((device) => device.local_only),
  });
  /** Every device known for long stays; the others are chosen one by one. */
  const all = $derived(lists.known.every((device) => keep.includes(device.id)));

  function chooseKnown(stay: boolean) {
    if (!plan) return;
    const known = lists.known.map((device) => device.id);
    keep = ids(plan).filter((id) => (known.includes(id) ? stay : keep.includes(id)));
  }

  /** In the order the devices show. */
  function choose(id: string, stays: boolean) {
    if (!plan) return;
    keep = ids(plan).filter((each) => (each === id ? stays : keep.includes(each)));
  }

  const nameOf = (device: SyncStanding) => deviceTitle(device.name, m.sync_unnamed_device());
  const since = (device: SyncStanding) => {
    if (device.known_since === null) return m.sync_move_since_unknown();
    return dayIn(device.known_since) === dayIn(now)
      ? m.sync_move_first_today()
      : m.sync_move_since({ date: dayIn(device.known_since) });
  };
  const kindOf = (device: SyncStanding) =>
    device.kind ? kindLabel(device.kind) : m.sync_gone_kind_unknown();
  const synced = (device: SyncStanding) =>
    device.last_synced === null
      ? null
      : m.sync_last_synced({ when: agoIn(device.last_synced, now) });
  const words = (facts: (string | null)[]) => facts.filter(Boolean).join(" · ");
  const factsOf = (device: SyncStanding) =>
    words([
      kindOf(device),
      since(device),
      device.same_name ? m.sync_move_same_name() : null,
      synced(device),
    ]);
</script>

{#snippet choices(devices: SyncStanding[], label: string)}
  <!-- Safari takes a list without markers for no list: the role says it is one. -->
  <ul role="list" aria-label={label}>
    {#each devices as device (device.id)}
      <li>
        <Checkbox
          label={nameOf(device)}
          description={factsOf(device)}
          checked={keep.includes(device.id)}
          disabled={busy}
          onchange={(stays) => choose(device.id, stays)}
        />
      </li>
    {/each}
  </ul>
{/snippet}

<AccountDialog
  bind:open={
    () => open,
    (next) => {
      if (next || !busy) open = next;
    }
  }
  title={m.sync_move_title()}
  width={520}
>
  {#if step === "code"}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void check();
      }}
    >
      <h3 tabindex="-1" bind:this={heading}>
        <span class="step">{m.sync_move_step({ step: 1, total: STEPS })}</span>
        {m.sync_move_code_heading()}
      </h3>
      <CodeField bind:this={field} bind:value={typed} bind:error label={m.sync_recovery_title()} />
      <footer>
        <Button disabled={busy} onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
        <Button type="submit" variant="primary" pending={busy} disabled={!typed.trim()}>
          {m.sync_move_continue()}
        </Button>
      </footer>
    </form>
  {:else if step === "keep" && plan}
    <h3 tabindex="-1" bind:this={heading}>
      <span class="step">{m.sync_move_step({ step: 2, total: STEPS })}</span>
      {m.sync_move_keep_heading()}
    </h3>
    <p class="error" role="alert">{error ?? ""}</p>
    {#if plan.devices.length}
      <p>{m.sync_move_keep_body()}</p>
      {#if lists.known.length}
        <div class="all">
          <Button size="compact" disabled={busy} onclick={() => chooseKnown(!all)}>
            {all ? m.sync_move_select_none() : m.sync_move_select_all()}
          </Button>
        </div>
        {@render choices(lists.known, m.sync_move_keep_heading())}
      {/if}
      {#if lists.flagged.length}
        <h4>{m.sync_move_flagged_title()}</h4>
        <p>{m.sync_move_flagged_body()}</p>
        {@render choices(lists.flagged, m.sync_move_flagged_title())}
      {/if}
      {#if lists.local.length}
        <h4>{m.sync_move_local_title()}</h4>
        <p>{m.sync_move_local_body()}</p>
        {@render choices(lists.local, m.sync_move_local_title())}
      {/if}
    {:else}
      <p>{m.sync_move_no_devices()}</p>
    {/if}
    <!-- Always here, so it is heard when the last choice goes. -->
    <p class="only" role="status">{keep.length ? "" : m.sync_move_only_this()}</p>
    <div class="old">
      <h4>{m.sync_move_old_title()}</h4>
      <p>{nameOf(plan.old_first)}</p>
      <p class="quiet">{words([kindOf(plan.old_first), synced(plan.old_first)])}</p>
      <p>{m.sync_move_old_out()}</p>
    </div>
    <p>{plan.has_its_rooms ? m.sync_move_rooms_stay() : m.sync_move_rooms_here()}</p>
    <footer>
      <Button disabled={busy} onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
      <Button variant="primary" pending={busy} onclick={() => void confirm()}>
        {m.sync_move_title()}
      </Button>
    </footer>
  {:else if step === "done"}
    <h3 tabindex="-1" bind:this={heading}>{m.sync_move_done_heading()}</h3>
    {#if keptAny}<p>{m.sync_move_done_links()}</p>{/if}
    <p>{m.sync_move_done_old()}</p>
    <p>{m.sync_move_done_code()}</p>
    <footer>
      <Button onclick={() => (open = false)}>{m.sync_recovery_not_now()}</Button>
      <Button variant="primary" onclick={showCode}>{m.sync_recovery_show()}</Button>
    </footer>
  {/if}
</AccountDialog>

<style>
  h3 {
    margin: 14px 0 12px;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 600;
    line-height: 1.4;
  }

  h3:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
    border-radius: var(--radius-control-compact);
  }

  .step {
    display: block;
    color: var(--color-muted);
    font-size: var(--text-label);
    font-weight: 500;
  }

  h4 {
    margin: 0 0 4px;
    color: var(--color-text);
    font-size: var(--text-body);
    font-weight: 600;
  }

  p {
    margin: 0 0 12px;
    font-size: var(--text-body);
    line-height: 1.5;
  }

  .error {
    color: var(--color-danger);
  }

  .error:empty,
  .only:empty {
    margin: 0;
  }

  .quiet {
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  .all {
    margin-block-end: 10px;
  }

  ul {
    display: grid;
    gap: 12px;
    margin: 0 0 16px;
    padding: 0;
    list-style: none;
    overflow-wrap: anywhere;
  }

  .old {
    margin-block-end: 12px;
    padding-block-start: 12px;
    border-block-start: 1px solid var(--color-border);
    overflow-wrap: anywhere;
  }

  .old p {
    margin-block-end: 2px;
  }
</style>
