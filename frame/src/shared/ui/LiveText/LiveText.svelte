<script lang="ts">
  /*
    Words for a live region (role="status") that is made together with them.
    Screen readers often say nothing of a region that arrives already
    filled, so the region is put in the page empty and its words follow one
    frame later, as a change they announce.
  */
  let { text }: { text: string } = $props();
  let shown = $state(false);

  $effect(() => {
    const frame = requestAnimationFrame(() => (shown = true));
    return () => cancelAnimationFrame(frame);
  });
</script>

{shown ? text : ""}
