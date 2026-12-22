<script module lang="ts">
  /** Whether a name is ro itself, which has no site mark to borrow. */
  export const isro = (name: string) => /^ro\b/iu.test(name.trim());
</script>

<script lang="ts">
  import RoTile from "$shared/ui/RoTile";

  let { size = 16 }: { size?: number } = $props();
</script>

<RoTile {size} />
