<script lang="ts">
  import { ApiError, api, type Invitation } from '../lib/api';
  import { inviteTargets, roleLabel, scopeLabel, type InviteTarget, type Role, type ScopeType } from '../lib/invite';
  import { session } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  interface Panel {
    membershipId: string;
    workspaceId: string;
    workspaceName: string;
    role: Role;
    scopeType: ScopeType;
    scopeId: string | null;
    targets: InviteTarget[];
  }

  // One invite panel per membership that may invite anyone.
  const panels = $derived.by(() => {
    const all: Panel[] = [];
    for (const m of session.memberships) {
      const targets = inviteTargets(m.role);
      if (targets.length > 0) {
        all.push({ membershipId: m.id, workspaceId: m.workspaceId, workspaceName: m.workspaceName, role: m.role, scopeType: m.scopeType, scopeId: m.scopeId, targets });
      }
    }
    return all;
  });

  const workspaces = $derived.by(() => {
    const byId = new Map<string, { id: string; name: string; roles: string[]; canInvite: boolean }>();
    for (const m of session.memberships) {
      const entry = byId.get(m.workspaceId) ?? { id: m.workspaceId, name: m.workspaceName, roles: [], canInvite: false };
      const scope = m.scopeType === 'property' ? `at property ${m.scopeId}` : 'workspace-wide';
      entry.roles.push(`${roleLabel(m.role)} (${scope})`);
      entry.canInvite ||= inviteTargets(m.role).length > 0;
      byId.set(m.workspaceId, entry);
    }
    return [...byId.values()];
  });

  let email = $state<Record<string, string>>({});
  let role = $state<Record<string, Role>>({});
  let scope = $state<Record<string, ScopeType>>({});
  let propertyId = $state<Record<string, string>>({});
  let created = $state<Record<string, string>>({});
  let pending = $state<Record<string, Invitation[]>>({});
  let error = $state<string | null>(null);
  let busy = $state(false);

  const link = (token: string) => `${window.location.origin}/accept?token=${encodeURIComponent(token)}`;

  // A property-scoped membership may only invite for that property.
  const scopes = (panel: Panel, target: Role): ScopeType[] => {
    const allowed = panel.targets.find((t) => t.role === target)?.scopes ?? [];
    return panel.scopeType === 'property' ? allowed.filter((s) => s === 'property') : allowed;
  };

  const defaultScope = (panel: Panel, target: Role): ScopeType => scopes(panel, target)[0] ?? 'workspace';

  async function loadPending(workspaceId: string) {
    pending[workspaceId] = await api.invitations(workspaceId);
  }

  $effect(() => {
    for (const workspace of workspaces) {
      if (workspace.canInvite && !pending[workspace.id]) {
        loadPending(workspace.id).catch(() => {});
      }
    }
  });

  async function invite(panel: Panel) {
    busy = true;
    error = null;
    try {
      const target = role[panel.membershipId] ?? panel.targets[0].role;
      const scopeType = scope[panel.membershipId] ?? defaultScope(panel, target);
      const scopeId = scopeType === 'property' ? (panel.scopeId ?? propertyId[panel.membershipId]) : undefined;
      const result = await api.invite(panel.workspaceId, { email: email[panel.membershipId] ?? '', role: target, scopeType, scopeId });
      created[panel.membershipId] = link(result.token);
      email[panel.membershipId] = '';
      await loadPending(panel.workspaceId);
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'The invitation could not be created.';
    } finally {
      busy = false;
    }
  }

  async function revoke(workspaceId: string, invitationId: string) {
    error = null;
    try {
      await api.revoke(workspaceId, invitationId);
      await loadPending(workspaceId);
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'The invitation could not be revoked.';
    }
  }
</script>

<Notice message={error} />

{#if workspaces.length === 0}
  <section class="card"><p class="hint">You hold no workspace membership yet. Accept an invitation to join one.</p></section>
{/if}

{#each workspaces as workspace (workspace.id)}
  <section class="card">
    <h2>{workspace.name}</h2>
    <p class="hint">You are {workspace.roles.join(' and ')}.</p>

    {#if pending[workspace.id]?.length}
      <h3>Pending invitations</h3>
      <ul class="list">
        {#each pending[workspace.id] as invitation (invitation.id)}
          <li>
            <span>{invitation.email} as {roleLabel(invitation.role)}, {scopeLabel(invitation.scopeType)}{invitation.scopeId ? ` ${invitation.scopeId}` : ''}</span>
            <Button onclick={() => revoke(workspace.id, invitation.id)}>Revoke</Button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  {#each panels.filter((p) => p.workspaceId === workspace.id) as panel (panel.membershipId)}
    <section class="card">
      <h3>Invite as {roleLabel(panel.role)}</h3>
      <form onsubmit={(event) => { event.preventDefault(); invite(panel); }} class="row">
        <Field label="Email">
          <input type="email" bind:value={email[panel.membershipId]} required />
        </Field>
        <Field label="Role">
          <select bind:value={role[panel.membershipId]}>
            {#each panel.targets as target (target.role)}
              <option value={target.role}>{roleLabel(target.role)}</option>
            {/each}
          </select>
        </Field>
        <Field label="Scope">
          {#if panel.scopeType === 'property'}
            <input value={`property ${panel.scopeId}`} disabled />
          {:else}
            <select bind:value={scope[panel.membershipId]}>
              {#each scopes(panel, role[panel.membershipId] ?? panel.targets[0].role) as option (option)}
                <option value={option}>{scopeLabel(option)}</option>
              {/each}
            </select>
          {/if}
        </Field>
        {#if (scope[panel.membershipId] ?? defaultScope(panel, role[panel.membershipId] ?? panel.targets[0].role)) === 'property' && panel.scopeType !== 'property'}
          <Field label="Property id">
            <input bind:value={propertyId[panel.membershipId]} placeholder="uuid" required />
          </Field>
        {/if}
        <Button type="submit" disabled={busy}>Invite</Button>
      </form>
      {#if created[panel.membershipId]}
        <p class="hint">Share this link once. It works for seven days.</p>
        <p class="invite-link"><code>{created[panel.membershipId]}</code>
          <Button onclick={() => navigator.clipboard?.writeText(created[panel.membershipId])}>Copy</Button>
        </p>
      {/if}
    </section>
  {/each}
{/each}
