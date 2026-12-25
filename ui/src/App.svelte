<script lang="ts">
  import { onMount } from 'svelte';
  import { current, navigate } from './lib/router';
  import { loadSession, session, signOut } from './lib/session.svelte';
  import AcceptInvite from './pages/AcceptInvite.svelte';
  import Home from './pages/Home.svelte';
  import Login from './pages/Login.svelte';
  import SignUp from './pages/SignUp.svelte';

  let route = $state(current());
  let loadError = $state<string | null>(null);

  function follow(event: MouseEvent) {
    const link = (event.target as Element).closest('a[data-nav]');
    if (!link) {
      return;
    }
    event.preventDefault();
    navigate(link.getAttribute('href') ?? '/');
  }

  onMount(() => {
    window.addEventListener('navigated', () => {
      route = current();
    });
    loadSession().catch(() => {
      loadError = 'The server did not answer.';
    });
  });

  async function leave() {
    await signOut();
    navigate('/login');
  }
</script>

<header class="bar">
  <a href="/" data-nav class="brand" onclick={follow}>propty</a>
  <nav>
    {#if session.user}
      <span class="who">{session.user.email}</span>
      <button onclick={leave}>Sign out</button>
    {:else}
      <a href="/login" data-nav onclick={follow}>Sign in</a>
      <a href="/signup" data-nav onclick={follow}>Create a workspace</a>
    {/if}
  </nav>
</header>

<main>
  {#if loadError}
    <p class="notice" role="alert">{loadError}</p>
  {:else if !session.loaded}
    <p class="hint">Loading…</p>
  {:else if route.name === 'signup'}
    <SignUp />
  {:else if route.name === 'login'}
    <Login next={route.next} />
  {:else if route.name === 'accept'}
    <AcceptInvite token={route.token} loggedIn={session.user !== null} />
  {:else if !session.user}
    <section class="card">
      <h2>Welcome</h2>
      <p class="hint"><a href="/login" data-nav onclick={follow}>Sign in</a> to see your workspaces.</p>
    </section>
  {:else}
    <Home />
  {/if}
</main>
