<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type Project } from '../lib/api';
  import { failure } from '../lib/api';
  import { currencyLabel, formatDate, formatMoney, projectStatusLabel, supportedCurrencies } from '../lib/projects';
  import { navigate } from '../lib/router';
  import { canCreateProjects, canReadProjects } from '../lib/permissions';
  import { session, workspaceName } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  let { workspaceId }: { workspaceId: string } = $props();

  let projects = $state<Project[]>([]);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let showForm = $state(false);

  let name = $state('');
  let description = $state('');
  let location = $state('');
  let budget = $state('');
  let currency = $state('NGN');
  let startDate = $state(today());
  let targetDate = $state('');

  const canCreate = $derived(canCreateProjects(session.memberships, workspaceId));
  const canRead = $derived(canReadProjects(session.memberships, workspaceId));
  const title = $derived(workspaceName(workspaceId) ?? 'Projects');

  onMount(load);

  function today(): string {
    return new Date().toISOString().slice(0, 10);
  }

  async function load() {
    error = null;
    try {
      projects = await api.projects.listProjects(workspaceId);
    } catch (caught) {
      error = failure(caught, 'The projects were not loaded.');
    } finally {
      loaded = true;
    }
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      const project = await api.projects.createProject(workspaceId, {
        name,
        description: description || undefined,
        location: location || undefined,
        plannedBudget: budget,
        currency: currency.trim().toUpperCase(),
        startDate,
        targetCompletionDate: targetDate,
      });
      navigate(`/projects/${project.id}`);
    } catch (caught) {
      error = failure(caught, 'The project was not created.');
    } finally {
      busy = false;
    }
  }
</script>

<div class="page-head">
  <h1>{title}</h1>
  <p class="muted">Projects and how far each one is.</p>
</div>

<Notice message={error} />

{#if canCreate}
  <div class="row">
    <Button variant="primary" onclick={() => (showForm = !showForm)}>
      {showForm ? 'Hide the form' : 'New project'}
    </Button>
  </div>
{/if}

{#if showForm && canCreate}
  <section class="card">
    <h2>New project</h2>
    <form onsubmit={create}>
      <Field label="Name">
        {#snippet children(id)}
          <input {id} bind:value={name} required maxlength="120" />
        {/snippet}
      </Field>
      <Field label="Description">
        {#snippet children(id)}
          <textarea {id} bind:value={description} rows="3" maxlength="2000"></textarea>
        {/snippet}
      </Field>
      <Field label="Site location">
        {#snippet children(id)}
          <input {id} bind:value={location} maxlength="200" />
        {/snippet}
      </Field>
      <div class="form-row">
        <Field label="Planned budget">
          {#snippet children(id)}
            <input {id} bind:value={budget} inputmode="decimal" placeholder="1250000.00" required />
          {/snippet}
        </Field>
        <Field label="Currency">
          {#snippet children(id)}
            <select {id} bind:value={currency} required>
            {#each supportedCurrencies as option (option)}
              <option value={option}>{currencyLabel(option)}</option>
            {/each}
          </select>
          {/snippet}
        </Field>
      </div>
      <div class="form-row">
        <Field label="Start date">
          {#snippet children(id)}
            <input {id} type="date" bind:value={startDate} required />
          {/snippet}
        </Field>
        <Field label="Target completion">
          {#snippet children(id)}
            <input {id} type="date" bind:value={targetDate} min={startDate} required />
          {/snippet}
        </Field>
      </div>
      <div><Button type="submit" variant="primary" disabled={busy}>Create project</Button></div>
    </form>
  </section>
{/if}

{#if !loaded}
  <p class="muted">Loading projects</p>
{:else if projects.length === 0}
  <section class="card">
    <div class="empty">
      <strong>No projects yet.</strong>
      {#if canCreate}
        <span>Select New project to plan the first one.</span>
      {:else if canRead}
        <span>No projects are shared with you in this workspace yet.</span>
      {:else}
        <span>You do not have access to build-mode projects in this workspace.</span>
      {/if}
    </div>
  </section>
{:else}
  <ul class="grid">
    {#each projects as project (project.id)}
      <li>
        <a class="card project" href="/projects/{project.id}" data-nav>
          <div class="card-head">
            <h2>{project.name}</h2>
            <span class="badge badge-{project.status}">{projectStatusLabel(project.status)}</span>
          </div>
          {#if project.location}<p class="muted">{project.location}</p>{/if}
          <dl class="dl">
            <dt>Budget</dt>
            <dd>{formatMoney(project.plannedBudget, project.currency)}</dd>
            <dt>Target</dt>
            <dd>{formatDate(project.targetCompletionDate)}</dd>
          </dl>
          <div class="progress" role="progressbar" aria-valuemin="0" aria-valuemax={project.milestonesTotal} aria-valuenow={project.milestonesCompleted} aria-label="Milestones completed">
            <span style:width={project.milestonesTotal === 0 ? '0%' : `${(100 * project.milestonesCompleted) / project.milestonesTotal}%`}></span>
          </div>
          <p class="muted">{project.milestonesCompleted} of {project.milestonesTotal} milestones completed</p>
        </a>
      </li>
    {/each}
  </ul>
{/if}
