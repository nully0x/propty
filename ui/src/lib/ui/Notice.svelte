<script lang="ts">
  interface Props {
    message: string | null;
    tone?: 'error' | 'info';
  }

  let { message, tone = 'error' }: Props = $props();
</script>

{#if message}
  <p class={['alert', `alert-${tone}`]} role={tone === 'error' ? 'alert' : 'status'}>
    {message}
  </p>
{/if}
