<script lang="ts">
  import { onMount } from 'svelte';
  import {
    api,
    failure,
    type Asset,
    type AssetType,
    type ImportBatch,
    type ImportReport,
  } from '../lib/api';
  import {
    assetSourceLabel,
    assetStatusLabel,
    assetTypeLabel,
    assetTypes,
  } from '../lib/assets';
  import { canCreateAsset } from '../lib/permissions';
  import { formatDate } from '../lib/projects';
  import { navigate } from '../lib/router';
  import { session, workspaceName } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  let { workspaceId }: { workspaceId: string } = $props();

  let assets = $state<Asset[]>([]);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let busy = $state(false);
  let showForm = $state(false);
  let showImport = $state(false);
  let imports = $state<ImportBatch[]>([]);
  let importFile = $state<FileList | undefined>(undefined);
  let preview = $state<ImportReport | null>(null);
  let skipInvalid = $state(false);
  let importing = $state(false);
  let committing = $state(false);
  let name = $state('');
  let assetType = $state<AssetType>('residential');
  let location = $state('');
  let size = $state('');
  let bedrooms = $state('');
  let bathrooms = $state('');

  const canCreate = $derived(canCreateAsset(session.memberships, workspaceId));
  const title = $derived(workspaceName(workspaceId) ?? 'Assets');

  onMount(load);

  async function load() {
    error = null;
    try {
      const [list, history] = await Promise.all([
        api.assets.listAssets(workspaceId),
        canCreate ? api.assets.listImports(workspaceId) : Promise.resolve([]),
      ]);
      assets = list;
      imports = history;
    } catch (caught) {
      error = failure(caught, 'The assets were not loaded.');
    } finally {
      loaded = true;
    }
  }

  async function loadImports() {
    imports = await api.assets.listImports(workspaceId);
  }

  async function uploadImport(event: SubmitEvent) {
    event.preventDefault();
    const file = importFile?.[0];
    if (!file) return;
    importing = true;
    error = null;
    notice = null;
    try {
      preview = await api.assets.importAssets(workspaceId, file);
      skipInvalid = preview.failedCount > 0 && preview.validCount > 0;
      await loadImports();
    } catch (caught) {
      error = failure(caught, 'The import file was not accepted.');
    } finally {
      importing = false;
    }
  }

  async function commitPreview() {
    if (!preview) return;
    committing = true;
    error = null;
    notice = null;
    try {
      const report = await api.assets.commitImport(workspaceId, preview.batchId, skipInvalid);
      preview = report;
      await load();
      await loadImports();
      notice = `Imported ${report.validCount} asset(s).`;
    } catch (caught) {
      error = failure(caught, 'The import was not committed.');
    } finally {
      committing = false;
    }
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      const asset = await api.assets.createExternalAsset(workspaceId, {
        name,
        assetType,
        location: location || undefined,
        size: size === '' ? undefined : Number(size),
        bedrooms: bedrooms === '' ? undefined : Number(bedrooms),
        bathrooms: bathrooms === '' ? undefined : Number(bathrooms),
      });
      navigate(`/assets/${asset.id}`);
    } catch (caught) {
      error = failure(caught, 'The asset was not created.');
    } finally {
      busy = false;
    }
  }
</script>

<div class="page-head">
  <p class="muted"><a href="/" data-nav>Back to workspaces</a></p>
  <h1>{title}</h1>
  <p class="muted">Completed builds and external properties in the asset vault.</p>
</div>

<Notice message={error} />
<Notice message={notice} tone="info" />

{#if canCreate}
  <div class="row">
    <div class="actions">
      <Button variant="primary" onclick={() => (showForm = !showForm)}>
        {showForm ? 'Hide the form' : '+ Add External Property'}
      </Button>
      <Button onclick={() => (showImport = !showImport)}>
        {showImport ? 'Hide import' : 'Import CSV'}
      </Button>
    </div>
  </div>
{/if}

{#if showImport && canCreate}
  <section class="card">
    <div class="card-head">
      <div>
        <h2>Import assets</h2>
        <p class="muted">Upload a CSV to preview. The exact file is stored before you commit.</p>
      </div>
    </div>
    <form class="form-row" onsubmit={uploadImport}>
      <Field label="CSV file">
        {#snippet children(id)}
          <input {id} type="file" accept=".csv,text/csv,.json,application/json" bind:files={importFile} required />
        {/snippet}
      </Field>
      <Button type="submit" variant="primary" disabled={importing}>Preview import</Button>
    </form>
    {#if preview}
      <div class="divider"></div>
      <div class="stack">
        <div class="row">
          <div>
            <h3>{preview.originalFileName}</h3>
            <p class="muted">
              {preview.totalRows} rows · {preview.validCount} valid · {preview.failedCount} failed ·
              <span class="badge badge-{preview.status === 'committed' ? 'verified' : preview.status === 'failed' ? 'disputed' : 'pending'}">
                {preview.status}
              </span>
            </p>
          </div>
          {#if preview.status === 'previewed' && preview.validCount > 0}
            <div class="actions">
              {#if preview.failedCount > 0}
                <label class="export-toggle">
                  <input type="checkbox" bind:checked={skipInvalid} />
                  Skip {preview.failedCount} invalid row(s)
                </label>
              {/if}
              <Button variant="primary" disabled={committing || (preview.failedCount > 0 && !skipInvalid)} onclick={commitPreview}>
                Commit import
              </Button>
            </div>
          {/if}
        </div>
        {#if preview.errors.length > 0}
          <div class="table-wrap">
            <table class="table">
              <thead>
                <tr>
                  <th scope="col">Row</th>
                  <th scope="col">Error</th>
                </tr>
              </thead>
              <tbody>
                {#each preview.errors as issue (issue.row)}
                  <tr>
                    <td>{issue.row}</td>
                    <td>{issue.message}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </div>
    {/if}
  </section>
{/if}

{#if canCreate && imports.length > 0}
  <section class="card">
    <div class="card-head">
      <h2>Import history</h2>
    </div>
    <div class="table-wrap">
      <table class="table">
        <thead>
          <tr>
            <th scope="col">File</th>
            <th scope="col">Status</th>
            <th scope="col">Rows</th>
            <th scope="col">Created</th>
            <th scope="col">Source</th>
          </tr>
        </thead>
        <tbody>
          {#each imports as batch (batch.id)}
            <tr>
              <td>{batch.originalFileName}</td>
              <td>
                <span class="badge badge-{batch.status === 'committed' ? 'verified' : batch.status === 'failed' ? 'disputed' : 'pending'}">
                  {batch.status}
                </span>
              </td>
              <td>{batch.validCount} valid / {batch.failedCount} failed</td>
              <td>{formatDate(batch.createdAt.slice(0, 10))}</td>
              <td><a href={batch.downloadUrl} target="_blank" rel="noopener">Download</a></td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>
{/if}

{#if showForm && canCreate}
  <section class="card">
    <h2>Add an external property</h2>
    <form onsubmit={create}>
      <Field label="Name">
        {#snippet children(id)}
          <input {id} bind:value={name} required maxlength="120" />
        {/snippet}
      </Field>
      <div class="form-row">
        <Field label="Type">
          {#snippet children(id)}
            <select {id} bind:value={assetType}>
              {#each assetTypes as option (option)}
                <option value={option}>{assetTypeLabel(option)}</option>
              {/each}
            </select>
          {/snippet}
        </Field>
        <Field label="Location">
          {#snippet children(id)}
            <input {id} bind:value={location} maxlength="200" />
          {/snippet}
        </Field>
      </div>
      <div class="form-row">
        <Field label="Size (sqm)">
          {#snippet children(id)}
            <input {id} type="number" min="0" step="any" bind:value={size} />
          {/snippet}
        </Field>
        <Field label="Bedrooms">
          {#snippet children(id)}
            <input {id} type="number" min="0" step="1" bind:value={bedrooms} />
          {/snippet}
        </Field>
        <Field label="Bathrooms">
          {#snippet children(id)}
            <input {id} type="number" min="0" step="1" bind:value={bathrooms} />
          {/snippet}
        </Field>
      </div>
      <div><Button type="submit" variant="primary" disabled={busy}>Create asset</Button></div>
    </form>
  </section>
{/if}

{#if !loaded}
  <p class="muted">Loading assets</p>
{:else if assets.length === 0}
  <section class="card">
    <div class="empty">
      <strong>No assets yet.</strong>
      {#if canCreate}
        <span>Add an external property, or hand over a completed project.</span>
      {:else}
        <span>Assets shared with you will appear here.</span>
      {/if}
    </div>
  </section>
{:else}
  <ul class="grid">
    {#each assets as asset (asset.id)}
      <li>
        <a class="card project" href="/assets/{asset.id}" data-nav>
          <div class="card-head">
            <h2>{asset.name}</h2>
            <div class="actions">
              <span class="badge badge-{asset.status}">{assetStatusLabel(asset.status)}</span>
              <span class="badge badge-source">{assetSourceLabel(asset.sourceType)}</span>
            </div>
          </div>
          {#if asset.location}<p class="muted">{asset.location}</p>{/if}
          <dl class="dl">
            <dt>Type</dt>
            <dd>{assetTypeLabel(asset.assetType)}</dd>
            {#if asset.size !== null}
              <dt>Size</dt>
              <dd>{asset.size} sqm</dd>
            {/if}
            {#if asset.bedrooms !== null}
              <dt>Bedrooms</dt>
              <dd>{asset.bedrooms}</dd>
            {/if}
          </dl>
        </a>
      </li>
    {/each}
  </ul>
{/if}
