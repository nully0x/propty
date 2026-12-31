<script lang="ts">
  import { roleLabel } from '../lib/invite';
  import { canReadProjects } from '../lib/permissions';
  import { session } from '../lib/session.svelte';

  const workspaces = $derived.by(() => {
    const byId = new Map<string, { id: string; name: string; roles: string[]; readsProjects: boolean }>();
    for (const m of session.memberships) {
      const entry =
        byId.get(m.workspaceId) ?? {
          id: m.workspaceId,
          name: m.workspaceName,
          roles: [],
          readsProjects: false,
        };
      const scope =
        m.scopeType === 'workspace'
          ? 'workspace owner'
          : m.scopeType === 'project'
            ? `project ${m.scopeId}`
            : `asset ${m.scopeId}`;
      entry.roles.push(`${roleLabel(m.role)} (${scope})`);
      entry.readsProjects ||= canReadProjects([m], m.workspaceId);
      byId.set(m.workspaceId, entry);
    }
    return [...byId.values()];
  });
</script>

<div class="page-head">
  <h1>Workspaces</h1>
  <p class="muted">Your personal workspace and the projects shared with you.</p>
</div>

{#if workspaces.length === 0}
  <section class="card">
    <div class="empty">
      <strong>You are not in a workspace yet.</strong>
      <span>Ask for an invitation to a project, then open the link it came with.</span>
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
      <div class="actions">
        {#if workspace.readsProjects}
          <a href="/workspaces/{workspace.id}/projects" data-nav>Projects</a>
        {/if}
        <a href="/workspaces/{workspace.id}/assets" data-nav>Assets</a>
      </div>
    </div>
  </section>
{/each}
