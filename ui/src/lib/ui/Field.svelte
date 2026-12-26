<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    error?: string;
    children: Snippet<[string]>;
  }

  let { label, error, children }: Props = $props();
  const id = $props.id();
</script>

<div class="field">
  <label for={id}>{label}</label>
  {@render children(id)}
  {#if error}<span class="error">{error}</span>{/if}
</div>
