<script lang="ts">
  import { onMount } from 'svelte';
  import {
    api,
    failure,
    maxFilesPerUpdate,
    type MediaAttachment,
    type Milestone,
    type MilestoneStatus,
    type ProgressUpdate,
    type Project,
    type ProjectStatus,
  } from '../lib/api';
  import {
    acceptedUploadTypes,
    fileSizeLabel,
    formatDate,
    formatDateTime,
    formatMoney,
    milestoneStatusLabel,
    projectStatusLabel,
  } from '../lib/projects';
  import { roleIn } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  let { projectId }: { projectId: string } = $props();

  type Tab = 'overview' | 'milestones' | 'feed';

  let project = $state<Project | null>(null);
  let milestones = $state<Milestone[]>([]);
  let items = $state<ProgressUpdate[]>([]);
  let nextCursor = $state<string | null>(null);
  let filterMilestoneId = $state('');
  let tab = $state<Tab>('overview');
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let busy = $state(false);

  let editing = $state(false);
  let nextStatus = $state<ProjectStatus>('planning');
  let name = $state('');
  let description = $state('');
  let location = $state('');
  let budget = $state('');
  let currency = $state('');
  let startDate = $state('');
  let targetDate = $state('');

  let addingMilestone = $state(false);
  let editingMilestoneId = $state<string | null>(null);
  let milestoneTitle = $state('');
  let milestoneTarget = $state('');
  let milestoneBudget = $state('');

  let posting = $state(false);
  let updateTitle = $state('');
  let updateBody = $state('');
  let updateMilestoneId = $state('');
  let recordedOn = $state('');
  let files = $state<FileList | undefined>(undefined);

  const canWrite = $derived(project !== null && roleIn(project.workspaceId) === 'developer');
  const locked = $derived(project?.status === 'completed' || project?.status === 'archived');
  const currencyCode = $derived(project?.currency);
  const statusOptions: ProjectStatus[] = ['planning', 'in_progress', 'on_hold', 'completed', 'archived'];
  const openMilestones = $derived(milestones.filter((milestone) => milestone.status !== 'completed'));
  const milestoneTitles = $derived(new Map(milestones.map((milestone) => [milestone.id, milestone.title])));

  onMount(load);

  async function load() {
    error = null;
    try {
      const [detail, list, page] = await Promise.all([
        api.projects.getProject(projectId),
        api.projects.listMilestones(projectId),
        api.projects.listUpdates(projectId, query()),
      ]);
      project = detail;
      milestones = list;
      items = page.items;
      nextCursor = page.nextCursor;
    } catch (caught) {
      error = failure(caught, 'The project was not loaded.');
    } finally {
      loaded = true;
    }
  }

  function query() {
    return { milestoneId: filterMilestoneId || undefined };
  }

  async function reloadDetail() {
    project = await api.projects.getProject(projectId);
    milestones = await api.projects.listMilestones(projectId);
  }

  function startEditing() {
    if (!project) return;
    name = project.name;
    description = project.description;
    location = project.location ?? '';
    budget = project.plannedBudget;
    currency = project.currency;
    startDate = project.startDate;
    targetDate = project.targetCompletionDate;
    nextStatus = project.status;
    editing = true;
    notice = null;
    error = null;
  }

  async function saveDetails(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      project = await api.projects.updateProject(projectId, {
        name,
        description,
        location: location || null,
        plannedBudget: budget,
        currency: currency.trim().toUpperCase(),
        startDate,
        targetCompletionDate: targetDate,
      });
      editing = false;
      notice = 'Details saved.';
    } catch (caught) {
      error = failure(caught, 'The details were not saved.');
    } finally {
      busy = false;
    }
  }

  async function changeStatus(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      project = await api.projects.updateProject(projectId, { status: nextStatus });
      notice = `Status changed to ${projectStatusLabel(project.status)}.`;
    } catch (caught) {
      error = failure(caught, 'The status was not changed.');
    } finally {
      busy = false;
    }
  }

  function openMilestoneForm(milestone: Milestone | null) {
    editingMilestoneId = milestone?.id ?? null;
    milestoneTitle = milestone?.title ?? '';
    milestoneTarget = milestone?.targetDate ?? '';
    milestoneBudget = milestone?.allocatedBudget ?? '';
    addingMilestone = milestone === null;
    error = null;
    notice = null;
  }

  async function saveMilestone(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      if (editingMilestoneId) {
        await api.projects.updateMilestone(projectId, editingMilestoneId, {
          title: milestoneTitle,
          targetDate: milestoneTarget || null,
          allocatedBudget: milestoneBudget || null,
        });
      } else {
        await api.projects.createMilestone(projectId, {
          title: milestoneTitle,
          targetDate: milestoneTarget || undefined,
          allocatedBudget: milestoneBudget || undefined,
        });
      }
      addingMilestone = false;
      editingMilestoneId = null;
      await reloadDetail();
    } catch (caught) {
      error = failure(caught, 'The milestone was not saved.');
    } finally {
      busy = false;
    }
  }

  async function setMilestoneStatus(milestone: Milestone, status: MilestoneStatus) {
    busy = true;
    error = null;
    try {
      await api.projects.updateMilestone(projectId, milestone.id, { status });
      await reloadDetail();
    } catch (caught) {
      error = failure(caught, 'The milestone was not changed.');
    } finally {
      busy = false;
    }
  }

  // A move swaps the milestone with its neighbour and sends the whole order.
  async function move(milestone: Milestone, step: number) {
    const index = milestones.findIndex((m) => m.id === milestone.id);
    const target = index + step;
    if (index < 0 || target < 0 || target >= milestones.length) return;
    const order = milestones.map((m) => m.id);
    [order[index], order[target]] = [order[target], order[index]];
    busy = true;
    error = null;
    notice = null;
    try {
      milestones = await api.projects.reorderMilestones(projectId, order);
      notice = `${milestone.title} moved ${step < 0 ? 'earlier' : 'later'}.`;
    } catch (caught) {
      error = failure(caught, 'The order was not changed.');
    } finally {
      busy = false;
    }
  }

  async function removeAttachment(attachment: MediaAttachment) {
    busy = true;
    error = null;
    notice = null;
    try {
      await api.projects.deleteMedia(attachment.id);
      items = items.map((item) => ({
        ...item,
        media: item.media.filter((other) => other.id !== attachment.id),
      }));
      notice = `${attachment.fileName} deleted.`;
    } catch (caught) {
      error = failure(caught, 'The file was not deleted.');
    } finally {
      busy = false;
    }
  }

  // A date before today backdates the visit; today and blank leave the stamp to the server.
  function recordedAt(): string | undefined {
    if (!recordedOn || recordedOn >= today()) return undefined;
    return `${recordedOn}T12:00:00Z`;
  }

  function today(): string {
    return new Date().toISOString().slice(0, 10);
  }

  async function post(event: SubmitEvent) {
    event.preventDefault();
    // The update and its first files go in one request; any more follow one by one.
    const picked = Array.from(files ?? []);
    const together = picked.slice(0, maxFilesPerUpdate);
    const rest = picked.slice(maxFilesPerUpdate);
    busy = true;
    error = null;
    notice = null;
    let update: ProgressUpdate;
    try {
      update = await api.projects.postUpdate(projectId, {
        title: updateTitle,
        body: updateBody,
        milestoneId: updateMilestoneId || undefined,
        recordedAt: recordedAt(),
      }, together);
    } catch (caught) {
      // A wrong file refuses the whole request, so nothing was stored and the form
      // keeps what was typed.
      error = failure(caught, 'The update was not posted.');
      busy = false;
      return;
    }
    updateTitle = '';
    updateBody = '';
    updateMilestoneId = '';
    recordedOn = '';
    files = undefined;
    tab = 'feed';

    let uploaded = together.length;
    for (const file of rest) {
      try {
        await api.projects.uploadMedia(projectId, update.id, file);
        uploaded += 1;
      } catch (caught) {
        error = `The update was posted, but ${file.name} was not uploaded: ${failure(caught, 'the server did not answer.')}`;
        break;
      }
    }
    await load();
    if (!error) {
      notice = uploaded === 0 ? 'Update posted.' : `Update posted with ${uploaded} file${uploaded === 1 ? '' : 's'}.`;
    }
    busy = false;
  }

  async function loadMore() {
    if (!nextCursor) return;
    busy = true;
    try {
      const page = await api.projects.listUpdates(projectId, { ...query(), cursor: nextCursor });
      items = [...items, ...page.items];
      nextCursor = page.nextCursor;
    } catch (caught) {
      error = failure(caught, 'More updates were not loaded.');
    } finally {
      busy = false;
    }
  }

  async function changeFilter() {
    busy = true;
    try {
      const page = await api.projects.listUpdates(projectId, query());
      items = page.items;
      nextCursor = page.nextCursor;
    } catch (caught) {
      error = failure(caught, 'The feed was not loaded.');
    } finally {
      busy = false;
    }
  }
</script>

{#if !loaded}
  <p class="muted">Loading project</p>
{:else if !project}
  <Notice message={error ?? 'The project was not loaded.'} />
{:else}
  <div class="page-head">
    <p class="muted"><a href="/workspaces/{project.workspaceId}/projects" data-nav>Back to projects</a></p>
    <h1>{project.name}</h1>
    <p class="muted">
      {#if project.location}{project.location} · {/if}
      <span class="badge badge-{project.status}">{projectStatusLabel(project.status)}</span>
    </p>
  </div>

  <Notice message={error} />
  <Notice message={notice} tone="info" />

  <div class="tabs" role="tablist" aria-label="Project sections">
    <button class="tab" type="button" role="tab" aria-selected={tab === 'overview'} onclick={() => (tab = 'overview')}>Overview</button>
    <button class="tab" type="button" role="tab" aria-selected={tab === 'milestones'} onclick={() => (tab = 'milestones')}>Milestones</button>
    <button class="tab" type="button" role="tab" aria-selected={tab === 'feed'} onclick={() => (tab = 'feed')}>Site feed</button>
  </div>

  {#if tab === 'overview'}
    <section class="card">
      <div class="card-head">
        <h2>Overview</h2>
        {#if canWrite && !editing && !locked}
          <Button size="small" onclick={startEditing}>Edit details</Button>
        {/if}
      </div>
      {#if locked && canWrite}
        <p class="muted">A {projectStatusLabel(project.status).toLowerCase()} project is read-only. Change its status to edit it.</p>
      {/if}
      {#if editing && canWrite}
        <form onsubmit={saveDetails}>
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
                <input {id} bind:value={budget} inputmode="decimal" required />
              {/snippet}
            </Field>
            <Field label="Currency">
              {#snippet children(id)}
                <input {id} bind:value={currency} maxlength="3" required />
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
          <div class="row">
            <Button type="submit" variant="primary" disabled={busy}>Save details</Button>
            <Button size="small" variant="quiet" onclick={() => (editing = false)}>Cancel</Button>
          </div>
        </form>
      {:else}
        <dl class="dl">
          <dt>Status</dt>
          <dd><span class="badge badge-{project.status}">{projectStatusLabel(project.status)}</span></dd>
          <dt>Planned budget</dt>
          <dd>{formatMoney(project.plannedBudget, project.currency)}</dd>
          <dt>Start</dt>
          <dd>{formatDate(project.startDate)}</dd>
          <dt>Target completion</dt>
          <dd>{formatDate(project.targetCompletionDate)}</dd>
          <dt>Milestones</dt>
          <dd>{project.milestonesCompleted} of {project.milestonesTotal} completed</dd>
          {#if project.description}
            <dt>Description</dt>
            <dd>{project.description}</dd>
          {/if}
        </dl>
      {/if}
      {#if canWrite && !editing}
        <div class="divider"></div>
        <form class="form-row" onsubmit={changeStatus}>
          <Field label="Status">
            {#snippet children(id)}
              <select {id} bind:value={nextStatus}>
                {#each statusOptions as status (status)}
                  <option value={status}>{projectStatusLabel(status)}</option>
                {/each}
              </select>
            {/snippet}
          </Field>
          <Button type="submit" disabled={busy || nextStatus === project.status}>Change status</Button>
        </form>
      {/if}
    </section>
  {:else if tab === 'milestones'}
    <section class="card">
      <div class="card-head">
        <h2>Milestones</h2>
        {#if canWrite && !locked && !addingMilestone && editingMilestoneId === null}
          <Button size="small" onclick={() => openMilestoneForm(null)}>Add milestone</Button>
        {/if}
      </div>
      {#if milestones.length === 0 && !addingMilestone}
        <div class="empty">
          <strong>No milestones yet.</strong>
          {#if canWrite}
            <span>Add the first one to plan the work.</span>
          {:else}
            <span>You see them here once the developer plans them.</span>
          {/if}
        </div>
      {:else}
        <ol class="milestones">
          {#each milestones as milestone, index (milestone.id)}
            <li class="milestone">
              <span class="milestone-number" aria-hidden="true">{milestone.sequenceOrder}</span>
              <div class="milestone-body">
                {#if editingMilestoneId === milestone.id}
                  <form onsubmit={saveMilestone}>
                    <Field label="Title">
                      {#snippet children(id)}
                        <input {id} bind:value={milestoneTitle} required maxlength="120" />
                      {/snippet}
                    </Field>
                    <div class="form-row">
                      <Field label="Target date">
                        {#snippet children(id)}
                          <input {id} type="date" bind:value={milestoneTarget} />
                        {/snippet}
                      </Field>
                      <Field label="Allocated budget">
                        {#snippet children(id)}
                          <input {id} bind:value={milestoneBudget} inputmode="decimal" placeholder={currencyCode} />
                        {/snippet}
                      </Field>
                    </div>
                    <div class="row">
                      <Button type="submit" variant="primary" disabled={busy}>Save milestone</Button>
                      <Button size="small" variant="quiet" onclick={() => (editingMilestoneId = null)}>Cancel</Button>
                    </div>
                  </form>
                {:else}
                  <div class="row">
                    <h3>{milestone.title}</h3>
                    <span class="badge badge-{milestone.status}">{milestoneStatusLabel(milestone.status)}</span>
                  </div>
                  <p class="muted">
                    {#if milestone.targetDate}Target {formatDate(milestone.targetDate)}{/if}
                    {#if milestone.targetDate && milestone.allocatedBudget} · {/if}
                    {#if milestone.allocatedBudget}{formatMoney(milestone.allocatedBudget, project.currency)} allocated{/if}
                    {#if !milestone.targetDate && !milestone.allocatedBudget}No target date or budget yet{/if}
                  </p>
                  {#if milestone.description}<p>{milestone.description}</p>{/if}
                  {#if canWrite && !locked}
                    <div class="actions">
                      <Button size="small" disabled={busy || index === 0} onclick={() => move(milestone, -1)}>Move earlier</Button>
                      <Button size="small" disabled={busy || index === milestones.length - 1} onclick={() => move(milestone, 1)}>Move later</Button>
                      <Button size="small" onclick={() => openMilestoneForm(milestone)}>Edit</Button>
                      {#if milestone.status === 'completed'}
                        <Button size="small" onclick={() => setMilestoneStatus(milestone, 'in_progress')}>Reopen</Button>
                      {:else}
                        <Button size="small" onclick={() => setMilestoneStatus(milestone, 'completed')}>Mark complete</Button>
                      {/if}
                    </div>
                  {/if}
                {/if}
              </div>
            </li>
          {/each}
          {#if addingMilestone}
            <li class="milestone">
              <span class="milestone-number" aria-hidden="true">{milestones.length + 1}</span>
              <form class="milestone-body" onsubmit={saveMilestone}>
                <Field label="Title">
                  {#snippet children(id)}
                    <input {id} bind:value={milestoneTitle} required maxlength="120" />
                  {/snippet}
                </Field>
                <div class="form-row">
                  <Field label="Target date">
                    {#snippet children(id)}
                      <input {id} type="date" bind:value={milestoneTarget} />
                    {/snippet}
                  </Field>
                  <Field label="Allocated budget">
                    {#snippet children(id)}
                      <input {id} bind:value={milestoneBudget} inputmode="decimal" placeholder={currencyCode} />
                    {/snippet}
                  </Field>
                </div>
                <div class="row">
                  <Button type="submit" variant="primary" disabled={busy}>Add milestone</Button>
                  <Button size="small" variant="quiet" onclick={() => (addingMilestone = false)}>Cancel</Button>
                </div>
              </form>
            </li>
          {/if}
        </ol>
      {/if}
    </section>
  {:else}
    <section class="card">
      <div class="card-head">
        <h2>Site feed</h2>
        <form class="form-row" onsubmit={(event) => event.preventDefault()}>
          <Field label="Milestone">
            {#snippet children(id)}
              <select {id} bind:value={filterMilestoneId} onchange={changeFilter}>
                <option value="">All milestones</option>
                {#each milestones as milestone (milestone.id)}
                  <option value={milestone.id}>{milestone.title}</option>
                {/each}
              </select>
            {/snippet}
          </Field>
        </form>
      </div>
      {#if canWrite && !locked}
        <form class="post" onsubmit={post}>
          <h3>Post update</h3>
          <Field label="Title">
            {#snippet children(id)}
              <input {id} bind:value={updateTitle} required maxlength="160" />
            {/snippet}
          </Field>
          <Field label="What happened on site">
            {#snippet children(id)}
              <textarea {id} bind:value={updateBody} rows="4" required maxlength="10000"></textarea>
            {/snippet}
          </Field>
          <div class="form-row">
            <Field label="Milestone">
              {#snippet children(id)}
                <select {id} bind:value={updateMilestoneId}>
                  <option value="">None</option>
                  {#each openMilestones as milestone (milestone.id)}
                    <option value={milestone.id}>{milestone.title}</option>
                  {/each}
                </select>
              {/snippet}
            </Field>
            <Field label="Site visit date">
              {#snippet children(id)}
                <input {id} type="date" bind:value={recordedOn} max={today()} />
              {/snippet}
            </Field>
            <Field label="Photos and documents">
              {#snippet children(id)}
                <input {id} type="file" accept={acceptedUploadTypes.join(',')} multiple bind:files />
              {/snippet}
            </Field>
          </div>
          <p class="muted">JPEG, PNG, WebP, or PDF. Each file up to 10 MB. Leave the date empty for today.</p>
          <div><Button type="submit" variant="primary" disabled={busy}>Post update</Button></div>
        </form>
        <div class="divider"></div>
      {/if}
      {#if items.length === 0}
        <div class="empty">
          <strong>No site updates yet.</strong>
          {#if canWrite}
            <span>Post the first one above.</span>
          {:else}
            <span>You see them here once the developer posts.</span>
          {/if}
        </div>
      {:else}
        <ol class="timeline">
          {#each items as update (update.id)}
            <li class="entry">
              <div class="row">
                <h3>{update.title}</h3>
                <span class="muted">{formatDateTime(update.recordedAt)}</span>
              </div>
              {#if update.milestoneId}
                <p class="muted">Milestone: {milestoneTitles.get(update.milestoneId)}</p>
              {/if}
              <p class="body">{update.body}</p>
              {#if update.media.length > 0}
                <ul class="thumbs">
                  {#each update.media as attachment (attachment.id)}
                    <li>
                      {#if attachment.contentType.startsWith('image/')}
                        <a href={attachment.downloadUrl} target="_blank" rel="noopener">
                          <img class="thumb" src={attachment.downloadUrl} alt={attachment.fileName} loading="lazy" />
                        </a>
                      {:else}
                        <a href={attachment.downloadUrl} download={attachment.fileName}>{attachment.fileName}</a>
                      {/if}
                      <span class="muted">{fileSizeLabel(attachment.fileSizeBytes)}</span>
                      {#if canWrite && !locked}
                        <Button size="small" variant="danger" disabled={busy} onclick={() => removeAttachment(attachment)}>Delete</Button>
                      {/if}
                    </li>
                  {/each}
                </ul>
              {/if}
            </li>
          {/each}
        </ol>
        {#if nextCursor}
          <div><Button size="small" onclick={loadMore} disabled={busy}>Load more</Button></div>
        {/if}
      {/if}
    </section>
  {/if}
{/if}
