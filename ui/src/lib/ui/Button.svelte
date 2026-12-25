<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    type?: 'button' | 'submit';
    onclick?: () => void;
    children?: Snippet;
    disabled?: boolean;
  }

  let { type = 'button', onclick, children, disabled = false }: Props = $props();
</script>

<button {type} {onclick} {disabled}>{children}</button>
