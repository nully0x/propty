<script lang="ts">
  import { ApiError, api } from '../lib/api';
  import { navigate } from '../lib/router';
  import { signedIn } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  interface Props {
    token: string | null;
    loggedIn: boolean;
  }

  let { token, loggedIn }: Props = $props();

  let password = $state('');
  let fullName = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function accept(payload: { password?: string; fullName?: string }) {
    busy = true;
    error = null;
    try {
      signedIn(await api.accept({ token: token ?? '', ...payload }));
      navigate('/');
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'The invitation was not accepted.';
    } finally {
      busy = false;
    }
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!loggedIn) {
      accept({ password, fullName });
    }
  }
</script>

<section class="card auth-card">
  <h1>Accept your invitation</h1>
  <Notice message={error} />
  {#if !token}
    <p class="muted">This link has no invitation. Ask the person who invited you for the full link.</p>
  {:else if loggedIn}
    <p class="muted">Accepting adds the role to your account.</p>
    <div>
      <Button variant="primary" block onclick={() => accept({})} disabled={busy}>
        {busy ? 'Accepting' : 'Accept invitation'}
      </Button>
    </div>
  {:else}
    <p class="muted">If the invitation is for a new email, this creates your account.</p>
    <form onsubmit={submit}>
      <Field label="Full name">
        {#snippet children(id)}
          <input {id} bind:value={fullName} autocomplete="name" required />
        {/snippet}
      </Field>
      <Field label="Password (8 or more characters)">
        {#snippet children(id)}
          <input {id} type="password" bind:value={password} autocomplete="new-password" minlength={8} required />
        {/snippet}
      </Field>
      <Button type="submit" variant="primary" block disabled={busy}>
        {busy ? 'Accepting' : 'Accept invitation'}
      </Button>
    </form>
    <p class="muted">
      Already have an account for that email?
      <a href="/login{token ? `?next=/accept?token=${encodeURIComponent(token)}` : ''}" data-nav>Sign in</a> first.
    </p>
  {/if}
</section>
