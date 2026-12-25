<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    error?: string;
    children: Snippet;
  }

  let { label, error, children }: Props = $props();
</script>

<div class="field">
  <span class="label">{label}</span>
  {children}
  {#if error}<span class="error">{error}</span>{/if}
</div>
