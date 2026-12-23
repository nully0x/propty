<script lang="ts">
  import { onMount } from 'svelte';
  import { checkHealth, HEALTH_PATH, type Health } from './lib/health';

  type View = Health | { kind: 'checking' };

  let health: View = $state({ kind: 'checking' });

  async function refresh() {
    health = { kind: 'checking' };
    health = await checkHealth();
  }

  onMount(refresh);
</script>

<main>
  <h1>propty</h1>

  <section class="card">
    <h2>API status</h2>

    {#if health.kind === 'checking'}
      <p class="status tone-neutral"><span class="dot"></span>Checking…</p>
    {:else if health.kind === 'healthy'}
      <p class="status tone-ok"><span class="dot"></span>Healthy</p>
    {:else if health.kind === 'unhealthy'}
      <p class="status tone-warn"><span class="dot"></span>Unhealthy: {health.detail}</p>
    {:else}
      <p class="status tone-bad"><span class="dot"></span>Unreachable ({health.cause})</p>
    {/if}

    <p class="route"><code>GET {HEALTH_PATH}</code></p>
    <button onclick={refresh} disabled={health.kind === 'checking'}>Refresh</button>
  </section>
</main>

<style>
  main {
    max-width: 32rem;
    margin: 0 auto;
    padding: var(--s-6) var(--s-4);
  }

  h1 {
    font-size: 1.25rem;
    letter-spacing: 0.02em;
  }

  .card {
    margin-top: var(--s-4);
    padding: var(--s-4);
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
  }

  h2 {
    font-size: 0.8rem;
    font-weight: 500;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--dim);
  }

  .status {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    margin: var(--s-3) 0;
    font-weight: 600;
  }

  .dot {
    width: 0.55rem;
    height: 0.55rem;
    border-radius: 50%;
    background: currentColor;
  }

  .tone-neutral {
    color: var(--dim);
  }

  .tone-ok {
    color: var(--green);
  }

  .tone-warn {
    color: var(--amber);
  }

  .tone-bad {
    color: var(--red);
  }

  .route {
    margin: 0 0 var(--s-3);
    color: var(--faint);
  }

  button {
    font: inherit;
    color: var(--ink);
    background: var(--hover);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: var(--s-2) var(--s-3);
    cursor: pointer;
    transition: background var(--ease);
  }

  button:hover:not(:disabled) {
    background: var(--line);
  }

  button:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>
