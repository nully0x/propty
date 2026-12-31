<script lang="ts">
  import { ApiError, api } from '../lib/api';
  import type { Role } from '../lib/invite';
  import { navigate } from '../lib/router';
  import { signedIn } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  const roles: { value: Role; label: string }[] = [
    { value: 'developer', label: 'Developer' },
    { value: 'client', label: 'Client or property owner' },
  ];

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
      error = caught instanceof ApiError ? caught.message : 'The account was not created.';
    } finally {
      busy = false;
    }
  }
</script>

<section class="card auth-card">
  <h1>Create your account</h1>
  <p class="muted">Your account starts with one personal workspace where you are the owner. Choose how you work on projects.</p>
  <Notice message={error} />
  <form onsubmit={submit}>
    <Field label="Full name">
      {#snippet children(id)}
        <input {id} bind:value={fullName} autocomplete="name" required />
      {/snippet}
    </Field>
    <Field label="Email">
      {#snippet children(id)}
        <input {id} type="email" bind:value={email} autocomplete="email" required />
      {/snippet}
    </Field>
    <Field label="Password (8 or more characters)">
      {#snippet children(id)}
        <input {id} type="password" bind:value={password} autocomplete="new-password" minlength={8} required />
      {/snippet}
    </Field>
    <Field label="Workspace name">
      {#snippet children(id)}
        <input {id} bind:value={workspaceName} placeholder="Acme Homes" required />
      {/snippet}
    </Field>
    <fieldset class="choice">
      <legend>I work as</legend>
      {#each roles as role (role.value)}
        <label><input type="radio" bind:group={startingRole} value={role.value} /> {role.label}</label>
      {/each}
    </fieldset>
    <Button type="submit" variant="primary" block disabled={busy}>
      {busy ? 'Creating your account' : 'Sign up'}
    </Button>
  </form>
  <p class="muted">Already have an account? <a href="/login" data-nav>Sign in</a></p>
</section>
