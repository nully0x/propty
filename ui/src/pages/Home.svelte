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

  // One invite form per membership that may invite anyone.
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
    const byId = new Map<
      string,
      { id: string; name: string; roles: string[]; canInvite: boolean; readsProjects: boolean }
    >();
    for (const m of session.memberships) {
      const entry =
        byId.get(m.workspaceId) ?? {
          id: m.workspaceId,
          name: m.workspaceName,
          roles: [],
          canInvite: false,
          readsProjects: false,
        };
      const scope = m.scopeType === 'property' ? `at property ${m.scopeId}` : 'workspace-wide';
      entry.roles.push(`${roleLabel(m.role)} (${scope})`);
      entry.canInvite ||= inviteTargets(m.role).length > 0;
      entry.readsProjects ||= m.role === 'developer' || m.role === 'client';
      byId.set(m.workspaceId, entry);
    }
    return [...byId.values()];
  });

  let email = $state<Record<string, string>>({});
  let role = $state<Record<string, Role>>({});
  let scope = $state<Record<string, ScopeType>>({});
  let propertyId = $state<Record<string, string>>({});
  let created = $state<Record<string, string>>({});
  let copied = $state<Record<string, boolean>>({});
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
      copied[panel.membershipId] = false;
      email[panel.membershipId] = '';
      await loadPending(panel.workspaceId);
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'The invitation was not sent.';
    } finally {
      busy = false;
    }
  }

  async function copyLink(panel: Panel) {
    await navigator.clipboard?.writeText(created[panel.membershipId]);
    copied[panel.membershipId] = true;
  }

  async function revoke(workspaceId: string, invitationId: string) {
    error = null;
    try {
      await api.revoke(workspaceId, invitationId);
      await loadPending(workspaceId);
    } catch (caught) {
      error = caught instanceof ApiError ? caught.message : 'The invitation was not revoked.';
    }
  }
</script>

<div class="page-head">
  <h1>Workspaces</h1>
  <p class="muted">Invite people to work with you. An invitation link works once and lasts seven days.</p>
</div>

<Notice message={error} />

{#if workspaces.length === 0}
  <section class="card">
    <div class="empty">
      <strong>You are not in a workspace yet.</strong>
      <span>Ask for an invitation, then open the link it came with.</span>
    </div>
  </section>
{/if}

{#each workspaces as workspace (workspace.id)}
  <section class="card">
    <div class="card-head">
      <div>
        <h2>{workspace.name}</h2>
        <p class="muted">Your role: {workspace.roles.join(' and ')}</p>
      </div>
      {#if workspace.readsProjects}
        <a href="/workspaces/{workspace.id}/projects" data-nav>Projects</a>
      {/if}
    </div>

    {#if pending[workspace.id]?.length}
      <div class="stack">
        <h3>Pending invitations</h3>
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th scope="col">Email</th>
                <th scope="col">Role</th>
                <th scope="col">Scope</th>
                <th scope="col"><span class="sr-only">Action</span></th>
              </tr>
            </thead>
            <tbody>
              {#each pending[workspace.id] as invitation (invitation.id)}
                <tr>
                  <td>{invitation.email}</td>
                  <td>{roleLabel(invitation.role)}</td>
                  <td>{scopeLabel(invitation.scopeType)}{invitation.scopeId ? ` ${invitation.scopeId}` : ''}</td>
                  <td class="actions">
                    <Button size="small" variant="danger" onclick={() => revoke(workspace.id, invitation.id)}>Revoke</Button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>
    {/if}

    {#each panels.filter((p) => p.workspaceId === workspace.id) as panel (panel.membershipId)}
      {#if pending[workspace.id]?.length}<div class="divider"></div>{/if}
      <div class="stack">
        <div>
          <h3>Invite someone</h3>
          <p class="muted">You invite as {roleLabel(panel.role)}.</p>
        </div>
        <form onsubmit={(event) => { event.preventDefault(); invite(panel); }} class="form-row">
          <Field label="Email">
            {#snippet children(id)}
              <input {id} type="email" bind:value={email[panel.membershipId]} required />
            {/snippet}
          </Field>
          <Field label="Role">
            {#snippet children(id)}
              <select {id} bind:value={role[panel.membershipId]}>
                {#each panel.targets as target (target.role)}
                  <option value={target.role}>{roleLabel(target.role)}</option>
                {/each}
              </select>
            {/snippet}
          </Field>
          <Field label="Scope">
            {#snippet children(id)}
              {#if panel.scopeType === 'property'}
                <input {id} value={`property ${panel.scopeId}`} disabled />
              {:else}
                <select {id} bind:value={scope[panel.membershipId]}>
                  {#each scopes(panel, role[panel.membershipId] ?? panel.targets[0].role) as option (option)}
                    <option value={option}>{scopeLabel(option)}</option>
                  {/each}
                </select>
              {/if}
            {/snippet}
          </Field>
          {#if (scope[panel.membershipId] ?? defaultScope(panel, role[panel.membershipId] ?? panel.targets[0].role)) === 'property' && panel.scopeType !== 'property'}
            <Field label="Property id">
              {#snippet children(id)}
                <input {id} bind:value={propertyId[panel.membershipId]} placeholder="uuid" required />
              {/snippet}
            </Field>
          {/if}
          <Button type="submit" variant="primary" disabled={busy}>Invite</Button>
        </form>
        {#if created[panel.membershipId]}
          <div class="token">
            <div>
              <p class="muted">Share this link once. It works for seven days.</p>
              <code>{created[panel.membershipId]}</code>
            </div>
            <Button size="small" onclick={() => copyLink(panel)}>
              {copied[panel.membershipId] ? 'Copied' : 'Copy link'}
            </Button>
          </div>
        {/if}
      </div>
    {/each}
  </section>
{/each}
