<script lang="ts">
  import { ApiError, api } from '../lib/api';
  import { navigate } from '../lib/router';
  import { signedIn } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  interface Props {
    next?: string | null;
  }

  let { next = null }: Props = $props();

  let email = $state('');
  let password = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      signedIn(await api.login({ email, password }));
      navigate(next ?? '/');
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'Sign in failed.';
    } finally {
      busy = false;
    }
  }
</script>

<section class="card auth-card">
  <h1>Sign in</h1>
  <p class="muted">Enter your email and password.</p>
  <Notice message={error} />
  <form onsubmit={submit}>
    <Field label="Email">
      {#snippet children(id)}
        <input {id} type="email" bind:value={email} autocomplete="email" required />
      {/snippet}
    </Field>
    <Field label="Password">
      {#snippet children(id)}
        <input {id} type="password" bind:value={password} autocomplete="current-password" required />
      {/snippet}
    </Field>
    <Button type="submit" variant="primary" block disabled={busy}>
      {busy ? 'Signing in' : 'Sign in'}
    </Button>
  </form>
  <p class="muted">Don't have an account? <a href="/signup" data-nav>Sign up</a></p>
</section>
