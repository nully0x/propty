<script lang="ts">
  import { onMount } from 'svelte';
  import { ApiError, failure } from './lib/api';
  import Mark from './lib/ui/Mark.svelte';
  import Button from './lib/ui/Button.svelte';
  import { current, navigate } from './lib/router';
  import { loadSession, session, signOut } from './lib/session.svelte';
  import AcceptInvite from './pages/AcceptInvite.svelte';
  import Asset from './pages/Asset.svelte';
  import Assets from './pages/Assets.svelte';
  import Account from './pages/Account.svelte';
  import Home from './pages/Home.svelte';
  import Login from './pages/Login.svelte';
  import Project from './pages/Project.svelte';
  import Projects from './pages/Projects.svelte';
  import SignUp from './pages/SignUp.svelte';

  let route = $state(current());
  let loadError = $state<string | null>(null);

  const auth = $derived(
    route.name === 'signup' || route.name === 'login' || route.name === 'accept',
  );

  // Every link marked data-nav stays inside the app.
  function follow(event: MouseEvent) {
    const link = (event.target as Element).closest('a[data-nav]');
    if (!link) {
      return;
    }
    event.preventDefault();
    navigate(link.getAttribute('href') ?? '/');
  }

  async function load() {
    loadError = null;
    try {
      await loadSession();
    } catch (error) {
      loadError = failure(error, 'The server did not answer.');
    }
  }

  async function leave() {
    await signOut();
    navigate('/login');
  }

  onMount(() => {
    window.addEventListener('navigated', () => {
      route = current();
    });
    document.addEventListener('click', follow);
    load();
  });
</script>

<header class="bar">
  <a href="/" data-nav class="brand"><Mark />propty</a>
  <nav>
    {#if session.user}
      <a href="/" data-nav>Home</a>
      <a href="/account" data-nav>Account</a>
      <span class="who">{session.user.email}</span>
      <Button size="small" onclick={leave}>Sign out</Button>
    {:else}
      <a href="/login" data-nav>Sign in</a>
      <Button size="small" variant="primary" onclick={() => navigate('/signup')}>Sign up</Button>
    {/if}
  </nav>
</header>

<main class={['', auth && 'auth', route.name === 'account' && 'narrow']}>
  {#if loadError}
    <p class="alert alert-error" role="alert">
      {loadError}
      <Button size="small" onclick={load}>Try again</Button>
    </p>
  {:else if !session.loaded}
    <p class="muted">Loading your account</p>
  {:else if route.name === 'signup'}
    <SignUp />
  {:else if route.name === 'login'}
    <Login next={route.next} />
  {:else if route.name === 'accept'}
    <AcceptInvite token={route.token} loggedIn={session.user !== null} />
  {:else if !session.user}
    <section class="card">
      <h1>Welcome</h1>
      <p class="muted">Sign in to see your workspaces, or create an account to start one.</p>
      <div class="stack">
        <a href="/login" data-nav>Sign in</a>
        <a href="/signup" data-nav>Sign up</a>
      </div>
    </section>
  {:else if route.name === 'account'}
    <Account />
  {:else if route.name === 'projects'}
    <Projects workspaceId={route.workspaceId} />
  {:else if route.name === 'project'}
    <Project projectId={route.projectId} />
  {:else if route.name === 'assets'}
    <Assets workspaceId={route.workspaceId} />
  {:else if route.name === 'asset'}
    <Asset assetId={route.assetId} />
  {:else}
    <Home />
  {/if}
</main>
