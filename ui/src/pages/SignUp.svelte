<script lang="ts">
  import { ApiError, api } from '../lib/api';
  import { navigate } from '../lib/router';
  import { signedIn } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';
  import type { Role } from '../lib/invite';

  let email = $state('');
  let password = $state('');
  let fullName = $state('');
  let workspaceName = $state('');
  let startingRole = $state<Role>('client');
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      signedIn(
        await api.register({ email, password, fullName, workspaceName, startingRole }),
      );
      navigate('/');
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'Sign up failed.';
    } finally {
      busy = false;
    }
  }
</script>

<section class="card">
  <h2>Create your workspace</h2>
  <p class="hint">Your account starts a workspace. Pick the role you hold in it.</p>
  <Notice message={error} />
  <form onsubmit={submit}>
    <Field label="Full name">
      <input bind:value={fullName} autocomplete="name" required />
    </Field>
    <Field label="Email">
      <input type="email" bind:value={email} autocomplete="email" required />
    </Field>
    <Field label="Password (8 or more characters)">
      <input type="password" bind:value={password} autocomplete="new-password" minlength="8" required />
    </Field>
    <Field label="Workspace name">
      <input bind:value={workspaceName} placeholder="Acme Homes" required />
    </Field>
    <fieldset class="toggle">
      <legend>I am a</legend>
      <label><input type="radio" bind:group={startingRole} value="developer" /> Developer</label>
        <label><input type="radio" bind:group={startingRole} value="client" /> Client or property owner</label>
    </fieldset>
    <Button type="submit" disabled={busy}>{busy ? 'Creating…' : 'Sign up'}</Button>
  </form>
  <p class="hint">Have an account? <a href="/login" data-nav>Sign in</a>.</p>
</section>
