<script lang="ts">
  interface Props {
    message: string | null;
  }

  let { message }: Props = $props();
</script>

{#if message}<p class="notice" role="alert">{message}</p>{/if}
