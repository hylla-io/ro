<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import {
    commands,
    type ShownName,
    type SyncEndsDevice,
    type SyncJoinRefusal,
  } from "$shared/ipc/bindings";
  import { deviceName } from "$shared/lib/shown-name";
  import { formatLocale } from "$shared/lib/format-locale";
  import * as m from "$shared/i18n/messages";
  import * as notices from "$session/notice.svelte";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import AccountDialog from "../account/AccountDialog.svelte";
  import { kindLabel } from "../../lib/sync";

  let {
    open = $bindable(false),
    onjoined,
  }: {
    open?: boolean;
    /** This computer joined another: the page should read it again. */
    onjoined: () => void;
  } = $props();

  // paste → (on the first computer of a group: ends, a plain question) →
  // code (both computers show it until the other allows this one) → joined
  // (the dialog closes) or an end that says why.
  // On a computer in another's group the first answer is "leave", which says
  // what to do first; there is no way through.
  type Step = "paste" | "ends" | "leave" | "code" | "old_version" | "refused" | "gone";
  let step = $state<Step>("paste");
  let link = $state("");
  let starting = $state(false);
  let refused = $state<SyncJoinRefusal | null>(null);
  let join = $state.raw<{ id: string; code: string } | null>(null);
  let otherName = $state.raw<ShownName | null>(null);
  let shown = $state<HTMLElement | undefined>();
  /** The devices joining would cut off, while the question shows. */
  let ending = $state.raw<SyncEndsDevice[]>([]);
  /** The group changed while the request waited: the question is asked again. */
  let changed = $state(false);
  /** The link kept while the question shows; it goes with the dialog. */
  let asked = "";
  /** The group this computer is in, while it is told to leave it first. */
  let group = $state.raw<{ name: ShownName | null; leaving: boolean } | null>(null);
  let keep = $state<HTMLButtonElement | undefined>();

  const refusals: Record<SyncJoinRefusal, () => string> = {
    not_a_link: m.sync_join_refusal_not_a_link,
    version: m.sync_join_refusal_version,
    this_computer: m.sync_join_refusal_this_computer,
    unreachable: m.sync_join_refusal_unreachable,
    used: m.sync_join_refusal_used,
    expired: m.sync_join_refusal_expired,
    sync_off: m.sync_join_refusal_sync_off,
    sync_off_here: m.sync_join_refusal_sync_off_here,
    unavailable: m.sync_join_refusal_unavailable,
    failed: m.sync_join_refusal_failed,
  };

  const ended = $derived.by(() => {
    if (step === "old_version")
      return otherName
        ? m.sync_join_old_version({ name: deviceName(otherName, m.sync_other_unnamed()) })
        : m.sync_join_old_version_unnamed();
    if (step === "refused") return m.sync_join_refused();
    if (step === "gone") return m.sync_join_gone();
    if (step === "leave" && group) {
      const { leaving } = group;
      const name = deviceName(group.name, "");
      if (leaving)
        return name ? m.sync_join_leaving_body({ name }) : m.sync_join_leaving_body_unnamed();
      return name ? m.sync_join_leave_body({ name }) : m.sync_join_leave_body_unnamed();
    }
    return "";
  });

  // Each time it opens it starts over; closing it while the other computer
  // has not answered withdraws the request.
  $effect(() => {
    if (open) untrack(opened);
    else untrack(closed);
  });

  function opened() {
    step = "paste";
    link = "";
    asked = "";
    ending = [];
    changed = false;
    group = null;
    refused = null;
    join = null;
    otherName = null;
  }

  function closed() {
    if (join) void commands.syncJoinCancel(join.id).catch(() => false);
    join = null;
    // The pasted link carries a secret: it does not outlive the dialog.
    link = "";
    asked = "";
  }

  onDestroy(closed);

  /** Focus follows the step, so a screen reader reads what is new. */
  async function show(next: Step) {
    step = next;
    await tick();
    shown?.focus();
  }

  /** Asks to join. On the first computer of a group the first answer is a
   *  question: joining ends that group. It is asked again, agreed for exactly
   *  the devices the question named, only after the person chose to. */
  async function start(agreed: string[] = []) {
    const again = agreed.length > 0;
    const text = again ? asked : link.trim();
    if (!text || starting) return;
    starting = true;
    refused = null;
    try {
      const result = await commands.syncJoinStart(text, agreed);
      if (!open) {
        // Closed while it asked: the request must not outlive the dialog.
        if (result.kind === "asked") void commands.syncJoinCancel(result.join_id);
        return;
      }
      if (result.kind === "refused") {
        refused = result.reason;
        if (again) step = "paste";
        return;
      }
      if (result.kind === "ends_group") {
        asked = text;
        changed = again;
        await askToEnd(result.devices);
        return;
      }
      if (result.kind === "leave_first") {
        group = { name: result.first_name, leaving: result.leaving };
        link = "";
        asked = "";
        await show("leave");
        return;
      }
      join = { id: result.join_id, code: result.code };
      link = "";
      asked = "";
      await show("code");
    } catch {
      refused = "failed";
      if (again) step = "paste";
    } finally {
      starting = false;
    }
  }

  async function askToEnd(devices: SyncEndsDevice[]) {
    ending = devices;
    step = "ends";
    await tick();
    // Cancel first: the safe answer is the one Enter gives.
    keep?.focus();
  }

  /** The person agrees to end the group for the devices the question names. */
  async function agree() {
    const agreed = ending.map((device) => device.id);
    if (!join) return start(agreed);
    if (starting) return;
    starting = true;
    const kept = await commands.syncJoinAgree(join.id, agreed).catch(() => false);
    starting = false;
    if (!kept) join = null;
    await show(kept ? "code" : "gone");
  }

  const endsName = (device: SyncEndsDevice) =>
    deviceName(device.name, device.kind ? kindLabel(device.kind) : m.sync_join_a_device());

  /** What joining ends, named device by device in the language's own list. */
  const endsBody = $derived.by(() => {
    const names = ending.map(endsName);
    if (names.length === 0) return m.sync_join_ends_body_none();
    if (names.length === 1) return m.sync_join_ends_body_one({ name: names[0]! });
    const list = new Intl.ListFormat(formatLocale(), { type: "conjunction" }).format(names);
    return m.sync_join_ends_body({ names: list });
  });

  // While the code shows, ask about every 2 s whether the other computer
  // has answered.
  $effect(() => {
    if (step !== "code" || !join) return;
    const id = join.id;
    let asking = false;
    const timer = setInterval(() => {
      if (asking) return;
      asking = true;
      commands
        .syncJoinState(id)
        .then((state) => {
          if (join?.id !== id || step !== "code") return;
          if (state.state === "waiting") return;
          if (state.state === "ends_group") {
            // The request still waits; nothing ends until the person agrees.
            changed = true;
            void askToEnd(state.devices);
            return;
          }
          join = null;
          if (state.state === "joined") {
            notices.show(
              state.name
                ? m.sync_join_joined({ name: deviceName(state.name, m.sync_other_unnamed()) })
                : m.sync_join_joined_unnamed(),
            );
            onjoined();
            open = false;
          } else if (state.state === "old_version") {
            otherName = state.name;
            void show("old_version");
          } else void show(state.state);
        })
        .catch(() => {
          // Asked again on the next tick.
        })
        .finally(() => (asking = false));
    }, 2000);
    return () => clearInterval(timer);
  });
</script>

<AccountDialog
  bind:open
  title={step === "ends"
    ? m.sync_join_ends_title()
    : step === "leave"
      ? m.sync_join_leave_title()
      : m.sync_join_title()}
  description={step === "paste" ? m.sync_join_row() : step === "ends" ? endsBody : undefined}
  width={440}
>
  {#if step === "paste"}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void start();
      }}
    >
      <Field
        label={m.sync_join_field()}
        bind:value={link}
        autocomplete="off"
        spellcheck="false"
        oninput={() => (refused = null)}
      />
      {#if refused}<p class="error" role="alert">{refusals[refused]()}</p>{/if}
      <footer>
        <Button onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
        <Button type="submit" variant="primary" pending={starting} disabled={!link.trim()}>
          {m.sync_join_button()}
        </Button>
      </footer>
    </form>
  {:else if step === "ends"}
    {#if changed}<p class="error" role="alert">{m.sync_join_ends_changed()}</p>{/if}
    <footer>
      <Button bind:ref={keep} onclick={() => (open = false)}>
        {m.sync_computer_cancel()}
      </Button>
      <Button variant="danger" pending={starting} onclick={() => void agree()}>
        {m.sync_join_ends_confirm()}
      </Button>
    </footer>
  {:else if step === "code" && join}
    <div class="ask">
      <p tabindex="-1" bind:this={shown}>{m.sync_join_code()}</p>
      <p
        class="digits"
        aria-label={m.sync_code_label({ digits: [...join.code.replace(/\s/gu, "")].join(" ") })}
      >
        {join.code}
      </p>
      <p class="quiet" role="status">{m.sync_waiting_computer()}</p>
    </div>
    <footer>
      <Button onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
    </footer>
  {:else}
    <p class="error" role="alert" tabindex="-1" bind:this={shown}>{ended}</p>
    <footer>
      <Button variant="primary" onclick={() => (open = false)}>{m.sync_done()}</Button>
    </footer>
  {/if}
</AccountDialog>

<style>
  p {
    margin: 0;
    font-size: var(--text-body);
    line-height: 1.5;
  }

  p:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
    border-radius: var(--radius-control-compact);
  }

  .ask {
    display: grid;
    justify-items: center;
    gap: 8px;
    text-align: center;
  }

  .digits {
    margin-block: 4px;
    color: var(--color-text);
    font-family: var(--font-mono);
    font-size: 2rem;
    font-variant-numeric: tabular-nums;
    font-weight: 600;
    letter-spacing: 0.08em;
  }

  .quiet {
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  .error {
    margin-block-start: 12px;
    color: var(--color-danger);
  }
</style>
