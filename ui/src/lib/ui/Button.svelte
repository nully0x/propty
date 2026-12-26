<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    type?: 'button' | 'submit';
    variant?: 'primary' | 'secondary' | 'danger' | 'quiet';
    size?: 'default' | 'small';
    block?: boolean;
    onclick?: (event: MouseEvent) => void;
    disabled?: boolean;
    children?: Snippet;
  }

  let {
    type = 'button',
    variant = 'secondary',
    size = 'default',
    block = false,
    onclick,
    disabled = false,
    children,
  }: Props = $props();
</script>

<button
  {type}
  {onclick}
  {disabled}
  class={['btn', `btn-${variant}`, size === 'small' && 'btn-sm', block && 'btn-block']}
>
  {@render children?.()}
</button>
