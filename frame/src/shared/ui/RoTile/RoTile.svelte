<script lang="ts">
  /** ro's app icon itself, its own squircle and shadow included, the
   *  same in either theme. */
  let { size = 16 }: { size?: number } = $props();
</script>

<img
  class="ro-tile"
  src="/ro-icon.png"
  srcset="/ro-icon.png 128w, /ro-icon@2x.png 256w"
  sizes={`${size}px`}
  width={size}
  height={size}
  alt=""
  aria-hidden="true"
  draggable="false"
/>

<style>
  .ro-tile {
    display: inline-block;
    flex: none;
    object-fit: contain;
  }
</style>
