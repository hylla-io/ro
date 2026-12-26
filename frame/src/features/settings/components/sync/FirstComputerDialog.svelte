<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import {
    commands,
    type SyncFirstCheck,
    type SyncFirstDone,
    type SyncFirstNext,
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
  import CodeGroups from "./CodeGroups.svelte";
  import StolenAdvice from "./StolenAdvice.svelte";

  let {
    open = $bindable(false),
    onmoved,
  }: {
    open?: boolean;
    /** This computer is first now: the page should read it again. */
    onmoved: () => void;
  } = $props();

  // code (typed, checked) → keep (the person says which devices stay) → save
  // (the new code shows, and nothing is signed until they saved it) → done
  // (this computer is first).
  type Step = "code" | "keep" | "save" | "done";
  const STEPS = 3;
  let step = $state<Step>("code");
  // The code opens the whole group: it goes with the dialog.
  let typed = $state("");
  let plan = $state.raw<SyncMovePlan | null>(null);
  let keep = $state.raw<string[]>([]);
  let keptAny = $state(false);
  // The code to come opens the whole group too: it is here only while it shows.
  let next = $state.raw<{ id: string; groups: string[] } | null>(null);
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

  /** Without I saved it the code to come goes, here and in Rust. */
  function drop() {
    if (next) void commands.syncNextForget().catch(() => {});
    next = null;
  }

  function forget() {
    drop();
    step = "code";
    typed = "";
    plan = null;
    keep = [];
    keptAny = false;
    error = null;
  }

  /** Focus goes to the step's heading, so a screen reader reads what is new. */
  async function show(to: Step) {
    step = to;
    await tick();
    heading?.focus();
  }

  /** The code did nothing: back to its field, with the reason. */
  async function refuse(reason: string) {
    drop();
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

  /** The devices changed since they showed: the person looks again. */
  async function lookAgain(changed: SyncMovePlan) {
    // What is new starts unchosen; a device still there keeps its choice.
    const before = keep;
    now = Date.now() / 1000;
    plan = changed;
    keep = ids(changed).filter((id) => before.includes(id));
    error = m.sync_move_changed();
    await show("keep");
  }

  /** Shows the code to come. Nothing is signed. */
  async function showNext() {
    if (busy || !plan) return;
    busy = true;
    error = null;
    const result = await commands
      .syncFirstNext(typed, keep, ids(plan))
      .catch((): SyncFirstNext => ({ kind: "failed" }));
    busy = false;
    if (result.kind === "refused") return refuse(refusalWords(result.reason));
    if (result.kind === "changed") return lookAgain(result.plan);
    if (result.kind === "failed") {
      error = m.sync_move_failed();
      return;
    }
    next = { id: result.id, groups: result.groups };
    await show("save");
  }

  /** The person saved the code to come: now the move happens. */
  async function confirm() {
    if (busy || !plan || !next) return;
    busy = true;
    error = null;
    const result = await commands
      .syncFirstConfirm(typed, keep, ids(plan), next.id)
      .catch((): SyncFirstDone => ({ kind: "failed" }));
    busy = false;
    if (result.kind === "refused") return refuse(refusalWords(result.reason));
    if (result.kind === "changed") return lookAgain(result.plan);
    if (result.kind === "failed") {
      error = m.sync_move_failed();
      return;
    }
    // Rust let go of the code; so does the page.
    next = null;
    typed = "";
    keptAny = keep.length > 0;
    plan = null;
    onmoved();
    await show("done");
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
      <StolenAdvice />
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
      <Button variant="primary" pending={busy} onclick={() => void showNext()}>
        {m.sync_move_continue()}
      </Button>
    </footer>
  {:else if step === "save" && next}
    <h3 tabindex="-1" bind:this={heading}>
      <span class="step">{m.sync_move_step({ step: 3, total: STEPS })}</span>
      {m.sync_recovery_next_heading()}
    </h3>
    <p>{m.sync_recovery_next_move()}</p>
    <CodeGroups groups={next.groups} next={next.id} />
    <p class="error" role="alert">{error ?? ""}</p>
    <footer>
      <Button disabled={busy} onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
      <Button variant="primary" pending={busy} onclick={() => void confirm()}>
        {m.sync_recovery_saved()}
      </Button>
    </footer>
  {:else if step === "done"}
    <h3 tabindex="-1" bind:this={heading}>{m.sync_move_done_heading()}</h3>
    {#if keptAny}<p>{m.sync_move_done_links()}</p>{/if}
    <p>{m.sync_move_done_old()}</p>
    <p>{m.sync_move_done_code()}</p>
    <p>{m.sync_move_done_check()}</p>
    <footer>
      <Button variant="primary" onclick={() => (open = false)}>{m.sync_done()}</Button>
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
