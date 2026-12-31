<script lang="ts">
  import { onMount } from 'svelte';
  import { api, failure, type Asset, type AssetType } from '../lib/api';
  import {
    assetSourceLabel,
    assetStatusLabel,
    assetTypeLabel,
    assetTypes,
  } from '../lib/assets';
  import { canCreateAsset } from '../lib/permissions';
  import { navigate } from '../lib/router';
  import { session, workspaceName } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  let { workspaceId }: { workspaceId: string } = $props();

  let assets = $state<Asset[]>([]);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let showForm = $state(false);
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
      assets = await api.assets.listAssets(workspaceId);
    } catch (caught) {
      error = failure(caught, 'The assets were not loaded.');
    } finally {
      loaded = true;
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

{#if canCreate}
  <div class="row">
    <Button variant="primary" onclick={() => (showForm = !showForm)}>
      {showForm ? 'Hide the form' : '+ Add External Property'}
    </Button>
  </div>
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
