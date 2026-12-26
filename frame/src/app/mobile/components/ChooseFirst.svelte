<script lang="ts">
  import { tick } from "svelte";
  import Button from "$shared/ui/Button";
  import LiveText from "$shared/ui/LiveText";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import { spokenName } from "../model/names";

  // Two computers say they are first: the person types the recovery code of
  // now, and this device goes by the computer it belongs to. While this device
  // looks for the first computer, typing that code has it look again at once.
  let { app }: { app: MobileController } = $props();

  const uid = $props.id();
  const kind = $derived(app.state.device === "iPad" ? "iPad" : "iPhone");
  const split = $derived(app.state.sync.split ?? null);
  const moved = $derived(app.state.sync.moved ?? null);
  const looks = $derived(!split && !!moved && !moved.out);
  /** It looks for more than a day: what else the person can do. */
  const long = $derived(
    looks && moved?.long
      ? copy.lookingLong(kind, moved.name ? spokenName(moved.name, app.state.sync.household) : null)
      : null,
  );
  const text = $derived.by(() => {
    if (looks) return copy.lookAgainHow(kind);
    const { followed, other } = split ?? {};
    return followed && other
      ? copy.twoFirst(
          spokenName(followed, app.state.sync.household),
          spokenName(other, app.state.sync.household),
        )
      : copy.twoFirstUnnamed;
  });
  // The code opens the whole group: it goes once it is used or put away.
  let typed = $state("");
  let asking = $state(false);
  let busy = $state(false);
  let problem = $state<string | null>(null);
  const done = {
    switched: () => copy.firstSwitched(kind),
    kept: () => copy.firstKept(kind),
    looking: () => copy.looksAgain(kind),
  };
  let said = $state<{ text: string; at: number } | null>(null);
  let field = $state<HTMLTextAreaElement | undefined>();
  let openButton = $state<HTMLButtonElement | undefined>();

  function say(words: string) {
    said = { text: words, at: (said?.at ?? 0) + 1 };
  }

  async function open() {
    said = null;
    asking = true;
    await tick();
    field?.focus();
  }

  async function close() {
    typed = "";
    problem = null;
    asking = false;
    await tick();
    openButton?.focus();
  }

  async function choose() {
    if (busy || !typed.trim()) return;
    busy = true;
    problem = null;
    const result = await app.chooseFirst(typed);
    busy = false;
    if (result === "switched" || result === "kept" || result === "looking") {
      await close();
      say(done[result]());
      return;
    }
    problem = copy.codeProblem[result];
    say(problem);
    field?.focus();
  }
</script>

{#if split || looks}
  <div class="row choose">
    {#if long}<p role="status">{long}</p>{/if}
    <p id={`${uid}-two`} role={split ? "status" : undefined}>{text}</p>
    {#if asking}
      <form
        onsubmit={(event) => {
          event.preventDefault();
          void choose();
        }}
      >
        <label class="field">
          <span>{copy.recoveryCode}</span>
          <textarea
            bind:this={field}
            bind:value={typed}
            rows="3"
            autocomplete="off"
            autocapitalize="characters"
            autocorrect="off"
            spellcheck="false"
            enterkeyhint="done"
            aria-invalid={problem ? true : undefined}
            aria-describedby={problem ? `${uid}-problem` : `${uid}-two`}
            oninput={() => (problem = null)}
            onkeydown={(event) => {
              if (event.key !== "Enter" || event.isComposing) return;
              event.preventDefault();
              void choose();
            }}></textarea>
        </label>
        {#if problem}<p id={`${uid}-problem`} class="error">{problem}</p>{/if}
        <div class="buttons">
          <Button variant="ghost" disabled={busy} onclick={() => void close()}>
            {copy.cancel}
          </Button>
          <Button type="submit" variant="primary" pending={busy} disabled={!typed.trim()}>
            {copy.useCode}
          </Button>
        </div>
      </form>
    {:else}
      <Button variant="secondary" bind:ref={openButton} onclick={() => void open()}>
        {copy.typeCode}
      </Button>
    {/if}
  </div>
{/if}
<p class="sr-only" role="status">
  {#if said}{#key said.at}<LiveText text={said.text} />{/key}{/if}
</p>

<style>
  .choose {
    position: relative;
    display: grid;
    justify-items: start;
    gap: 10px;
    padding: 12px 16px;
  }

  p {
    margin: 0;
    color: var(--color-text);
    font-size: 0.9375rem;
    line-height: 1.45;
  }

  form {
    display: grid;
    gap: 8px;
    inline-size: 100%;
  }

  .field {
    display: grid;
    gap: 6px;
  }

  .field span {
    color: var(--color-muted);
    font-size: 0.875rem;
    font-weight: 600;
  }

  textarea {
    box-sizing: border-box;
    inline-size: 100%;
    min-block-size: 44px;
    padding: 10px 12px;
    border: 0;
    border-radius: var(--radius-control);
    outline: none;
    background: var(--color-field);
    color: var(--color-text);
    font-family: var(--font-mono);
    font-size: 1rem;
    resize: none;
  }

  textarea:focus {
    box-shadow: var(--shadow-field-focus);
  }

  textarea[aria-invalid="true"] {
    box-shadow: 0 0 0 2px var(--color-danger);
  }

  .error {
    color: var(--color-danger);
    font-size: 0.875rem;
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
</style>
