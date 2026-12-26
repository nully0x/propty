<script lang="ts">
  import { roleLabel, scopeLabel } from '../lib/invite';
  import { navigate } from '../lib/router';
  import { session, signOut } from '../lib/session.svelte';
  import { setTheme, theme, type ThemeChoice } from '../lib/theme.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';

  const themes: { value: ThemeChoice; label: string }[] = [
    { value: 'system', label: 'System' },
    { value: 'light', label: 'Light' },
    { value: 'dark', label: 'Dark' },
  ];

  async function leave() {
    await signOut();
    navigate('/login');
  }
</script>

<div class="page-head">
  <h1>Account</h1>
  <p class="muted">Your profile, your workspaces, and how propty looks on this device.</p>
</div>

<section class="card">
  <h2>Profile</h2>
  <dl class="dl">
    <dt>Name</dt>
    <dd>{session.user?.fullName}</dd>
    <dt>Email</dt>
    <dd>{session.user?.email}</dd>
  </dl>
</section>

<section class="card">
  <h2>Appearance</h2>
  <form class="form-row">
    <Field label="Theme">
      {#snippet children(id)}
        <select {id} value={theme.choice} onchange={(event) => setTheme(event.currentTarget.value as ThemeChoice)}>
          {#each themes as option (option.value)}
            <option value={option.value}>{option.label}</option>
          {/each}
        </select>
      {/snippet}
    </Field>
  </form>
  <p class="muted">System uses the setting of this device. Your choice is saved in this browser.</p>
</section>

<section class="card">
  <h2>Workspaces</h2>
  {#if session.memberships.length === 0}
    <div class="empty">
      <strong>You are not in a workspace yet.</strong>
      <span>Ask for an invitation, then open the link it came with.</span>
    </div>
  {:else}
    <div class="table-wrap">
      <table class="table">
        <thead>
          <tr>
            <th scope="col">Workspace</th>
            <th scope="col">Your role</th>
            <th scope="col">Scope</th>
          </tr>
        </thead>
        <tbody>
          {#each session.memberships as membership (membership.id)}
            <tr>
              <td>{membership.workspaceName}</td>
              <td>{roleLabel(membership.role)}</td>
              <td>{scopeLabel(membership.scopeType)}{membership.scopeId ? ` ${membership.scopeId}` : ''}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<section class="card">
  <h2>Session</h2>
  <p class="muted">You are signed in on this browser.</p>
  <div><Button onclick={leave}>Sign out</Button></div>
</section>
