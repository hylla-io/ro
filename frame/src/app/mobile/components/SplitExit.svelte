<script lang="ts">
  import { SquareArrowShrink01Icon } from "@hugeicons/core-free-icons";
  import IconButton from "$shared/ui/IconButton";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";

  let {
    app,
    refocus,
  }: {
    app: MobileController;
    /** Where the focus goes once the split, and this button with it, is gone. */
    refocus: () => HTMLElement | null | undefined;
  } = $props();

  /** True from a press that held the focus until the split has ended. */
  let returning = $state(false);

  function exit(event: MouseEvent) {
    returning = event.currentTarget === document.activeElement;
    void app.closeSplit();
  }

  // The button leaves with the split. Focus it held would fall to the page
  // body, so it goes to a control that stays; focus the user has since moved
  // elsewhere is left where it is.
  $effect(() => {
    if (!returning || app.split?.shown) return;
    returning = false;
    const active = document.activeElement;
    if (active === null || active === document.body) refocus()?.focus();
  });
</script>

<!-- Shown whenever a split is: the one way out, by name, at 44 points. -->
{#if app.split?.shown}
  <IconButton
    icon={SquareArrowShrink01Icon}
    label={copy.exitSplit}
    size={20}
    buttonSize={44}
    onclick={exit}
  />
{/if}
