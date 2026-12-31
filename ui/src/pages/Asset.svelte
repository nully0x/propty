<script lang="ts">
  import { onMount } from 'svelte';
  import {
    api,
    failure,
    type Asset,
    type AssetDocument,
    type AssetStatus,
    type DocumentCategory,
    type Invitation,
  } from '../lib/api';
  import {
    assetSourceLabel,
    assetStatusLabel,
    assetStatuses,
    assetTypeLabel,
    documentCategories,
    documentCategoryLabel,
    operationalDocumentCategories,
  } from '../lib/assets';
  import { roleLabel } from '../lib/invite';
  import {
    assetAccess,
    canDeleteAssetDocument,
    canInviteToAsset,
    canManageAsset,
    canUploadAssetDocuments,
  } from '../lib/permissions';
  import { fileSizeLabel, formatDate } from '../lib/projects';
  import { session } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  let { assetId }: { assetId: string } = $props();

  let asset = $state<Asset | null>(null);
  let documents = $state<AssetDocument[]>([]);
  let pendingInvites = $state<Invitation[]>([]);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let busy = $state(false);
  let uploading = $state(false);
  let inviting = $state(false);

  let nextStatus = $state<AssetStatus>('active');
  let docTitle = $state('');
  let docCategory = $state<DocumentCategory>('manual');
  let docExpires = $state('');
  let docVisible = $state(false);
  let docFile = $state<FileList | undefined>(undefined);

  let inviteEmail = $state('');
  let inviteRole = $state<'property_manager' | 'tenant'>('tenant');
  let inviteLink = $state<string | null>(null);
  let inviteCopied = $state(false);

  const access = $derived(
    asset
      ? assetAccess(session.memberships, asset.workspaceId, assetId)
      : { admin: false, roles: [] },
  );
  const canManage = $derived(canManageAsset(access));
  const canUpload = $derived(canUploadAssetDocuments(access));
  const canDelete = $derived(canDeleteAssetDocument(access));
  const canInvite = $derived(canInviteToAsset(access));
  const uploadCategories = $derived(
    canManage ? documentCategories : operationalDocumentCategories,
  );

  onMount(load);

  async function load() {
    error = null;
    try {
      const [found, docs] = await Promise.all([
        api.assets.getAsset(assetId),
        api.assets.listDocuments(assetId),
      ]);
      asset = found;
      documents = docs;
      nextStatus = found.status;
      if (canInviteToAsset(assetAccess(session.memberships, found.workspaceId, assetId))) {
        await loadInvites(found.workspaceId);
      }
    } catch (caught) {
      error = failure(caught, 'The asset was not loaded.');
    } finally {
      loaded = true;
    }
  }

  async function refreshDocuments() {
    documents = await api.assets.listDocuments(assetId);
  }

  async function loadInvites(workspaceId: string) {
    try {
      const list = await api.invitations(workspaceId);
      pendingInvites = list.filter(
        (invitation) => invitation.scopeType === 'asset' && invitation.scopeId === assetId,
      );
    } catch (caught) {
      error = failure(caught, 'The asset invitations were not loaded.');
    }
  }

  async function saveStatus(event: SubmitEvent) {
    event.preventDefault();
    if (!asset) return;
    busy = true;
    error = null;
    notice = null;
    try {
      asset = await api.assets.updateAsset(assetId, { status: nextStatus });
      notice = 'Asset status updated.';
    } catch (caught) {
      error = failure(caught, 'The asset status was not updated.');
    } finally {
      busy = false;
    }
  }

  async function upload(event: SubmitEvent) {
    event.preventDefault();
    const file = docFile?.[0];
    if (!file) return;
    uploading = true;
    error = null;
    notice = null;
    try {
      await api.assets.uploadDocument(
        assetId,
        {
          title: docTitle,
          category: docCategory,
          expiresAt: docExpires || undefined,
          visibleToTenant: docVisible,
        },
        file,
      );
      docTitle = '';
      docExpires = '';
      docVisible = false;
      docFile = undefined;
      await refreshDocuments();
      notice = 'Document uploaded to the vault.';
    } catch (caught) {
      error = failure(caught, 'The document was not uploaded.');
    } finally {
      uploading = false;
    }
  }

  async function deleteDocument(id: string) {
    error = null;
    notice = null;
    try {
      await api.assets.deleteDocument(id);
      await refreshDocuments();
      notice = 'Document deleted.';
    } catch (caught) {
      error = failure(caught, 'The document was not deleted.');
    }
  }

  async function invite(event: SubmitEvent) {
    event.preventDefault();
    if (!asset) return;
    inviting = true;
    error = null;
    notice = null;
    try {
      const result = await api.invite(asset.workspaceId, {
        email: inviteEmail,
        role: inviteRole,
        scopeType: 'asset',
        scopeId: assetId,
      });
      inviteLink = window.location.origin + '/accept?token=' + encodeURIComponent(result.token);
      inviteCopied = false;
      inviteEmail = '';
      notice = 'Invitation created.';
      await loadInvites(asset.workspaceId);
    } catch (caught) {
      error = failure(caught, 'The invitation was not sent.');
    } finally {
      inviting = false;
    }
  }

  async function copyInviteLink() {
    if (!inviteLink) return;
    await navigator.clipboard?.writeText(inviteLink);
    inviteCopied = true;
  }

  async function revokeInvite(id: string) {
    if (!asset) return;
    error = null;
    try {
      await api.revoke(asset.workspaceId, id);
      await loadInvites(asset.workspaceId);
    } catch (caught) {
      error = failure(caught, 'The invitation was not revoked.');
    }
  }
</script>

{#if !loaded}
  <p class="muted">Loading asset</p>
{:else if !asset}
  <Notice message={error ?? 'The asset was not loaded.'} />
{:else}
  <div class="page-head">
    <p class="muted"><a href="/workspaces/{asset.workspaceId}/assets" data-nav>Back to assets</a></p>
    <h1>{asset.name}</h1>
    <p class="muted">
      {assetTypeLabel(asset.assetType)}
      {#if asset.location} · {asset.location}{/if}
    </p>
    <div class="actions">
      <span class="badge badge-{asset.status}">{assetStatusLabel(asset.status)}</span>
      <span class="badge badge-source">{assetSourceLabel(asset.sourceType)}</span>
    </div>
  </div>

  <Notice message={error} />
  <Notice message={notice} tone="info" />

  <section class="card">
    <div class="card-head">
      <h2>Overview</h2>
    </div>
    <dl class="dl">
      <dt>Type</dt>
      <dd>{assetTypeLabel(asset.assetType)}</dd>
      <dt>Location</dt>
      <dd>{asset.location ?? 'Not set'}</dd>
      {#if asset.size !== null}
        <dt>Size</dt>
        <dd>{asset.size} sqm</dd>
      {/if}
      {#if asset.bedrooms !== null}
        <dt>Bedrooms</dt>
        <dd>{asset.bedrooms}</dd>
      {/if}
      {#if asset.bathrooms !== null}
        <dt>Bathrooms</dt>
        <dd>{asset.bathrooms}</dd>
      {/if}
      <dt>Status</dt>
      <dd><span class="badge badge-{asset.status}">{assetStatusLabel(asset.status)}</span></dd>
      {#if asset.handedOverAt}
        <dt>Handed over</dt>
        <dd>{formatDate(asset.handedOverAt.slice(0, 10))}</dd>
      {/if}
    </dl>
    {#if asset.sourceProjectId}
      <div class="divider"></div>
      <p class="muted">
        This asset came from a completed construction project.
        <a href="/projects/{asset.sourceProjectId}" data-nav>View construction project &amp; payment ledger</a>
      </p>
    {/if}
    {#if canManage}
      <div class="divider"></div>
      <form class="form-row" onsubmit={saveStatus}>
        <Field label="Status">
          {#snippet children(id)}
            <select {id} bind:value={nextStatus}>
              {#each assetStatuses as status (status)}
                <option value={status}>{assetStatusLabel(status)}</option>
              {/each}
            </select>
          {/snippet}
        </Field>
        <Button type="submit" disabled={busy || nextStatus === asset.status}>Update status</Button>
      </form>
    {/if}
  </section>

  <section class="card">
    <div class="card-head">
      <div>
        <h2>Document Vault</h2>
        <p class="muted">Blueprints, warranties, manuals, and title documents.</p>
      </div>
    </div>

    {#if documents.length === 0}
      <div class="empty">
        <strong>No documents yet.</strong>
        <span>The vault is ready for the first document.</span>
      </div>
    {:else}
      <ul class="vault-list">
        {#each documents as document (document.id)}
          <li class="vault-item">
            <div class="row">
              <div>
                <strong>{document.title}</strong>
                <p class="muted">
                  {documentCategoryLabel(document.category)} · {document.fileName} · {fileSizeLabel(document.fileSizeBytes)}
                </p>
              </div>
              <div class="actions">
                {#if document.expiryWarning && document.expiresAt}
                  <span class="badge badge-pending">Expires {formatDate(document.expiresAt)}</span>
                {:else if document.expiresAt}
                  <span class="muted">Expires {formatDate(document.expiresAt)}</span>
                {/if}
                <span class="badge badge-source">{document.visibleToTenant ? 'Visible to tenant' : 'Private'}</span>
              </div>
            </div>
            <div class="actions">
              <a href={document.downloadUrl} target="_blank" rel="noopener">Download</a>
              {#if canDelete}
                <Button size="small" variant="danger" onclick={() => deleteDocument(document.id)}>Delete</Button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}

    {#if canUpload}
      <div class="divider"></div>
      <form class="post" onsubmit={upload}>
        <h3>Upload a document</h3>
        <div class="form-row">
          <Field label="Title">
            {#snippet children(id)}
              <input {id} bind:value={docTitle} required maxlength="160" />
            {/snippet}
          </Field>
          <Field label="Category">
            {#snippet children(id)}
              <select {id} bind:value={docCategory}>
                {#each uploadCategories as category (category)}
                  <option value={category}>{documentCategoryLabel(category)}</option>
                {/each}
              </select>
            {/snippet}
          </Field>
          <Field label="Expiry date">
            {#snippet children(id)}
              <input {id} type="date" bind:value={docExpires} />
            {/snippet}
          </Field>
        </div>
        <div class="form-row">
          <Field label="File">
            {#snippet children(id)}
              <input {id} type="file" accept="application/pdf,image/jpeg,image/png,image/webp" bind:files={docFile} required />
            {/snippet}
          </Field>
          <label class="export-toggle">
            <input type="checkbox" bind:checked={docVisible} />
            Visible to tenant
          </label>
          <Button type="submit" variant="primary" disabled={uploading}>Upload document</Button>
        </div>
        <p class="muted">PDF, JPEG, PNG, or WebP. Up to 25 MiB.</p>
      </form>
    {/if}
  </section>

  {#if canInvite}
    <section class="card">
      <div class="card-head">
        <div>
          <h2>Team &amp; Access</h2>
          <p class="muted">Invite a property manager or tenant to this asset only.</p>
        </div>
      </div>
      {#if pendingInvites.length > 0}
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th scope="col">Email</th>
                <th scope="col">Role</th>
                <th scope="col"><span class="sr-only">Action</span></th>
              </tr>
            </thead>
            <tbody>
              {#each pendingInvites as invitation (invitation.id)}
                <tr>
                  <td>{invitation.email}</td>
                  <td>{roleLabel(invitation.role)}</td>
                  <td class="actions">
                    <Button size="small" variant="danger" onclick={() => revokeInvite(invitation.id)}>Revoke</Button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
        <div class="divider"></div>
      {/if}
      <form class="form-row" onsubmit={invite}>
        <Field label="Email">
          {#snippet children(id)}
            <input {id} type="email" bind:value={inviteEmail} required />
          {/snippet}
        </Field>
        <Field label="Role">
          {#snippet children(id)}
            <select {id} bind:value={inviteRole}>
              <option value="tenant">Tenant</option>
              <option value="property_manager">Property manager</option>
            </select>
          {/snippet}
        </Field>
        <Button type="submit" variant="primary" disabled={inviting}>Invite</Button>
      </form>
      {#if inviteLink}
        <div class="token">
          <div>
            <p class="muted">Share this link once. It works for seven days.</p>
            <code>{inviteLink}</code>
          </div>
          <Button size="small" onclick={copyInviteLink}>
            {inviteCopied ? 'Copied' : 'Copy link'}
          </Button>
        </div>
      {/if}
    </section>
  {/if}
{/if}
