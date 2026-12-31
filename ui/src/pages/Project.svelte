<script lang="ts">
  import { onMount } from 'svelte';
  import {
    api,
    failure,
    type BudgetSummary,
    type Invitation,
    maxFilesPerUpdate,
    type MediaAttachment,
    type Milestone,
    type MilestoneStatus,
    type ProgressUpdate,
    type Project,
    type ProjectStatus,
    type Transaction,
    type TransactionDetail,
    type TransactionDirection,
    type TransactionStatus,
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
  import {
    counterpartyRole,
    ledgerFilters,
    transactionDirectionLabel,
    transactionEventLabel,
    transactionStatusLabel,
    type LedgerFilter,
  } from '../lib/ledger';
  import { auditFilename, buildAuditCsv, buildAuditPdf, reportThemeFromCss } from '../lib/audit';
  import { roleLabel } from '../lib/invite';
  import {
    canManageProjects,
    canReportProgress,
    projectInviteRoles,
    projectRoles,
    type ProjectInviteRole,
  } from '../lib/permissions';
  import { session } from '../lib/session.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Field from '../lib/ui/Field.svelte';
  import Lock from '../lib/ui/Lock.svelte';
  import Notice from '../lib/ui/Notice.svelte';

  let { projectId }: { projectId: string } = $props();

  type Tab = 'overview' | 'milestones' | 'feed' | 'ledger';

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

  let transactions = $state<Transaction[]>([]);
  let ledgerFilter = $state<LedgerFilter>('all');
  let ledgerCursor = $state<string | null>(null);
  let ledgerLoaded = $state(false);
  let ledgerBusy = $state(false);
  let logOpen = $state(false);
  let logDirection = $state<TransactionDirection>('payment_in');
  let logAmount = $state('');
  let logReference = $state('');
  let logDescription = $state('');
  let logPaidAt = $state(today());
  let logMilestoneId = $state('');
  let logProofFiles = $state<FileList | undefined>(undefined);
  let detail = $state<TransactionDetail | null>(null);
  let detailLoading = $state(false);
  let disputeOpen = $state(false);
  let disputeReason = $state('');
  let resubmitOpen = $state(false);
  let resubmitAmount = $state('');
  let resubmitReference = $state('');
  let resubmitDescription = $state('');
  let resubmitPaidAt = $state('');
  let resubmitProof = $state<FileList | undefined>(undefined);

  let summary = $state<BudgetSummary | null>(null);
  let includeVoided = $state(false);
  let exporting = $state(false);
  let handedOverAssetId = $state<string | null>(null);
  let handingOver = $state(false);

  let pendingInvites = $state<Invitation[]>([]);
  let inviteEmail = $state('');
  let inviteRole = $state<ProjectInviteRole>('client');
  let inviteLink = $state<string | null>(null);
  let inviteCopied = $state(false);
  let inviteBusy = $state(false);

  const currentRoles = $derived(project ? projectRoles(session.memberships, project.workspaceId, projectId) : []);
  const canManageProject = $derived(project !== null && canManageProjects(currentRoles));
  const canReport = $derived(project !== null && canReportProgress(currentRoles));
  const inviteTargets = $derived(project ? projectInviteRoles(session.memberships, project.workspaceId, projectId) : []);
  const selectedInviteRole = $derived(
    inviteTargets.includes(inviteRole) ? inviteRole : (inviteTargets[0] ?? 'client'),
  );
  const currentUserId = $derived(session.user?.id ?? null);
  const canLedger = $derived(currentRoles.some((role) => role === 'developer' || role === 'client'));
  const locked = $derived(project?.status === 'completed' || project?.status === 'archived');
  const currencyCode = $derived(project?.currency);
  const statusOptions: ProjectStatus[] = ['planning', 'in_progress', 'on_hold', 'completed', 'archived'];
  const openMilestones = $derived(milestones.filter((milestone) => milestone.status !== 'completed'));
  const milestoneTitles = $derived(new Map(milestones.map((milestone) => [milestone.id, milestone.title])));

  onMount(load);

  async function load() {
    error = null;
    try {
      const [detail, list, page, assetId] = await Promise.all([
        api.projects.getProject(projectId),
        api.projects.listMilestones(projectId),
        api.projects.listUpdates(projectId, query()),
        api.assets.projectAssetId(projectId).catch(() => null),
      ]);
      project = detail;
      milestones = list;
      items = page.items;
      nextCursor = page.nextCursor;
      handedOverAssetId = assetId;
      if (canManageProjects(projectRoles(session.memberships, detail.workspaceId, projectId))) {
        await refreshBudget();
      }
      if (projectInviteRoles(session.memberships, detail.workspaceId, projectId).length > 0) {
        await loadPendingInvites(detail.workspaceId);
      }
    } catch (caught) {
      error = failure(caught, 'The project was not loaded.');
    } finally {
      loaded = true;
    }
  }

  function query() {
    return { milestoneId: filterMilestoneId || undefined };
  }

  function isNegative(amount: string): boolean {
    return amount.trim().startsWith('-');
  }

  function clampPercent(value: number): number {
    if (!Number.isFinite(value)) return 0;
    return Math.max(0, Math.min(100, value));
  }

  function percentOf(value: string, total: string): number {
    const base = Number(total);
    return base > 0 ? (Number(value) / base) * 100 : 0;
  }

  function verifiedPercent(data: BudgetSummary): number {
    return clampPercent(data.percentFunded);
  }

  function pendingPercent(data: BudgetSummary): number {
    const room = Math.max(0, 100 - verifiedPercent(data));
    return Math.min(room, clampPercent(percentOf(data.pendingAmount, data.plannedBudget)));
  }

  async function refreshBudget() {
    try {
      summary = await api.ledger.budgetSummary(projectId);
    } catch (caught) {
      error = failure(caught, 'The budget summary was not loaded.');
    }
  }

  async function loadPendingInvites(workspaceId: string) {
    try {
      const list = await api.invitations(workspaceId);
      pendingInvites = list.filter(
        (invitation) => invitation.scopeType === 'project' && invitation.scopeId === projectId,
      );
    } catch (caught) {
      error = failure(caught, 'The project invitations were not loaded.');
    }
  }

  async function inviteToProject(event: SubmitEvent) {
    event.preventDefault();
    if (!project) return;
    inviteBusy = true;
    error = null;
    notice = null;
    try {
      const result = await api.invite(project.workspaceId, {
        email: inviteEmail,
        role: selectedInviteRole,
        scopeType: 'project',
        scopeId: projectId,
      });
      inviteLink = window.location.origin + '/accept?token=' + encodeURIComponent(result.token);
      inviteCopied = false;
      inviteEmail = '';
      notice = 'Invitation created.';
      await loadPendingInvites(project.workspaceId);
    } catch (caught) {
      error = failure(caught, 'The invitation was not sent.');
    } finally {
      inviteBusy = false;
    }
  }

  async function copyInviteLink() {
    if (!inviteLink) return;
    await navigator.clipboard?.writeText(inviteLink);
    inviteCopied = true;
  }

  async function revokeInvite(id: string) {
    if (!project) return;
    error = null;
    try {
      await api.revoke(project.workspaceId, id);
      await loadPendingInvites(project.workspaceId);
    } catch (caught) {
      error = failure(caught, 'The invitation was not revoked.');
    }
  }

  async function downloadAudit(format: 'csv' | 'pdf') {
    exporting = true;
    error = null;
    notice = null;
    try {
      const pack = await api.ledger.auditPack(projectId, { includeVoided });
      const filename = auditFilename(pack, format);
      const blob = format === 'csv'
        ? new Blob([buildAuditCsv(pack)], { type: 'text/csv;charset=utf-8' })
        : new Blob([buildAuditPdf(pack, reportThemeFromCss())], { type: 'application/pdf' });
      const url = URL.createObjectURL(blob);
      const link = document.createElement('a');
      link.href = url;
      link.download = filename;
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 0);
      notice = format === 'csv' ? 'CSV audit pack exported.' : 'PDF audit pack exported.';
    } catch (caught) {
      error = failure(caught, 'The audit pack was not exported.');
    } finally {
      exporting = false;
    }
  }

  async function reloadDetail() {
    project = await api.projects.getProject(projectId);
    milestones = await api.projects.listMilestones(projectId);
    handedOverAssetId = await api.assets.projectAssetId(projectId).catch(() => null);
    if (canLedger) await refreshBudget();
  }

  async function handoverAsset() {
    handingOver = true;
    error = null;
    notice = null;
    try {
      const asset = await api.assets.handoverProject(projectId);
      handedOverAssetId = asset.id;
      notice = 'Project handed over to the asset vault.';
    } catch (caught) {
      error = failure(caught, 'The project was not handed over.');
    } finally {
      handingOver = false;
    }
  }

  function startEditing() {
    if (!project) return;
    name = project.name;
    description = project.description;
    location = project.location ?? '';
    budget = project.plannedBudget;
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
  async function openTab(next: Tab) {
    tab = next;
    if (next === 'ledger') {
      await loadLedger(ledgerFilter);
    } else {
      closeDetail();
    }
  }

  async function loadLedger(filter: LedgerFilter = ledgerFilter, cursor?: string) {
    ledgerBusy = true;
    error = null;
    try {
      const page = await api.ledger.listTransactions(projectId, {
        status: filter === 'all' ? undefined : filter,
        limit: 20,
        cursor,
      });
      transactions = cursor ? [...transactions, ...page.items] : page.items;
      ledgerCursor = page.nextCursor;
      ledgerLoaded = true;
    } catch (caught) {
      error = failure(caught, 'The ledger was not loaded.');
    } finally {
      ledgerBusy = false;
    }
  }

  async function setLedgerFilter(next: LedgerFilter) {
    ledgerFilter = next;
    await loadLedger(next);
  }

  async function loadMoreLedger() {
    if (ledgerCursor) {
      await loadLedger(ledgerFilter, ledgerCursor);
    }
  }

  function isCreator(tx: Transaction): boolean {
    return currentUserId !== null && tx.createdByUserId === currentUserId;
  }

  function isCounterparty(tx: Transaction): boolean {
    if (tx.createdByUserId === currentUserId) return false;
    if (tx.createdByRole !== 'developer' && tx.createdByRole !== 'client') return false;
    return currentRoles.includes(counterpartyRole(tx.createdByRole));
  }

  async function refreshDetailIfOpen(id: string) {
    if (!detail || detail.id !== id) return;
    try {
      detail = await api.ledger.getTransaction(id);
    } catch (caught) {
      detail = null;
      error = failure(caught, 'The transaction was not loaded.');
    }
  }

  async function openDetail(id: string, mode?: 'dispute' | 'resubmit') {
    detailLoading = true;
    error = null;
    notice = null;
    disputeOpen = false;
    disputeReason = '';
    resubmitOpen = false;
    try {
      const loaded = await api.ledger.getTransaction(id);
      detail = loaded;
      if (mode === 'dispute') {
        disputeOpen = true;
      } else if (mode === 'resubmit') {
        startResubmit(loaded);
      }
    } catch (caught) {
      detail = null;
      error = failure(caught, 'The transaction was not loaded.');
    } finally {
      detailLoading = false;
    }
  }

  function closeDetail() {
    detail = null;
    disputeOpen = false;
    resubmitOpen = false;
  }

  function verifyCurrent() {
    if (detail) void verifyEntry(detail.id);
  }

  function voidCurrent() {
    if (detail) void voidEntry(detail.id);
  }

  function resubmitCurrent() {
    if (detail) startResubmit(detail);
  }

  function startResubmit(tx: Transaction) {
    resubmitAmount = tx.amount;
    resubmitReference = tx.paymentReference;
    resubmitDescription = tx.description;
    resubmitPaidAt = tx.paidAt;
    resubmitProof = undefined;
    disputeOpen = false;
    resubmitOpen = true;
  }

  async function submitLog(event: SubmitEvent) {
    event.preventDefault();
    if (!project) return;
    ledgerBusy = true;
    error = null;
    notice = null;
    try {
      await api.ledger.logTransaction(
        projectId,
        {
          amount: logAmount,
          currency: project.currency,
          direction: logDirection,
          paymentReference: logReference,
          description: logDescription || undefined,
          paidAt: logPaidAt,
          milestoneId: logMilestoneId || undefined,
        },
        logProofFiles?.[0],
      );
      logOpen = false;
      logAmount = '';
      logReference = '';
      logDescription = '';
      logMilestoneId = '';
      logProofFiles = undefined;
      logDirection = 'payment_in';
      logPaidAt = today();
      await loadLedger(ledgerFilter);
      await refreshBudget();
      notice = 'Payment logged.';
    } catch (caught) {
      error = failure(caught, 'The payment was not logged.');
    } finally {
      ledgerBusy = false;
    }
  }

  async function verifyEntry(id: string) {
    ledgerBusy = true;
    error = null;
    notice = null;
    try {
      await api.ledger.verifyTransaction(id);
      await loadLedger(ledgerFilter);
      await refreshBudget();
      await refreshDetailIfOpen(id);
      notice = 'Payment verified.';
    } catch (caught) {
      error = failure(caught, 'The payment was not verified.');
    } finally {
      ledgerBusy = false;
    }
  }

  async function voidEntry(id: string) {
    ledgerBusy = true;
    error = null;
    notice = null;
    try {
      await api.ledger.voidTransaction(id);
      await loadLedger(ledgerFilter);
      await refreshBudget();
      await refreshDetailIfOpen(id);
      notice = 'Payment voided.';
    } catch (caught) {
      error = failure(caught, 'The payment was not voided.');
    } finally {
      ledgerBusy = false;
    }
  }

  async function submitDispute(event: SubmitEvent) {
    event.preventDefault();
    if (!detail) return;
    const id = detail.id;
    ledgerBusy = true;
    error = null;
    notice = null;
    try {
      await api.ledger.disputeTransaction(id, disputeReason);
      disputeOpen = false;
      disputeReason = '';
      await loadLedger(ledgerFilter);
      await refreshBudget();
      await refreshDetailIfOpen(id);
      notice = 'Payment disputed.';
    } catch (caught) {
      error = failure(caught, 'The payment was not disputed.');
    } finally {
      ledgerBusy = false;
    }
  }

  async function submitResubmit(event: SubmitEvent) {
    event.preventDefault();
    if (!detail) return;
    const id = detail.id;
    ledgerBusy = true;
    error = null;
    notice = null;
    try {
      await api.ledger.resubmitTransaction(
        id,
        {
          amount: resubmitAmount,
          paymentReference: resubmitReference,
          description: resubmitDescription,
          paidAt: resubmitPaidAt,
        },
        resubmitProof?.[0],
      );
      resubmitOpen = false;
      await loadLedger(ledgerFilter);
      await refreshBudget();
      await refreshDetailIfOpen(id);
      notice = 'Payment resubmitted.';
    } catch (caught) {
      error = failure(caught, 'The payment was not resubmitted.');
    } finally {
      ledgerBusy = false;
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

  {#if summary && canLedger}
    <section class="card budget-summary" aria-label="Budget summary">
      <div class="kpi-grid">
        <div class="kpi">
          <span class="kpi-label">Planned budget</span>
          <strong class="kpi-value">{formatMoney(summary.plannedBudget, summary.currency)}</strong>
        </div>
        <div class="kpi">
          <span class="kpi-label">Verified paid</span>
          <strong class="kpi-value kpi-verified">{formatMoney(summary.verifiedPaid, summary.currency)}</strong>
          <span class="kpi-note">{summary.percentFunded.toFixed(0)}% funded</span>
        </div>
        <div class="kpi">
          <span class="kpi-label">Pending sign-off</span>
          <strong class="kpi-value kpi-pending">{formatMoney(summary.pendingAmount, summary.currency)}</strong>
          <span class="kpi-note">Disputed: {formatMoney(summary.disputedAmount, summary.currency)}</span>
        </div>
        <div class="kpi">
          <span class="kpi-label">Remaining</span>
          <strong class={`kpi-value${isNegative(summary.remainingBudget) ? ' kpi-negative' : ''}`}>{formatMoney(summary.remainingBudget, summary.currency)}</strong>
          <span class="kpi-note">{isNegative(summary.remainingBudget) ? 'Over budget' : 'Available'}</span>
        </div>
      </div>
      <div class="budget-bar" role="progressbar" aria-label="Verified and pending funding progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(clampPercent(summary.percentFunded))}>
        <span class="budget-bar-verified" style:width={`${verifiedPercent(summary)}%`}></span>
        <span class="budget-bar-pending" style:width={`${pendingPercent(summary)}%`}></span>
      </div>
      <p class="muted budget-counts">
        {summary.verifiedCount} verified · {summary.pendingCount} pending · {summary.disputedCount} disputed ({formatMoney(summary.disputedAmount, summary.currency)}) · {summary.voidedCount} voided
      </p>
    </section>
  {/if}

  <div class="tabs" role="tablist" aria-label="Project sections">
    <button class="tab" type="button" role="tab" aria-selected={tab === 'overview'} onclick={() => openTab('overview')}>Overview</button>
    <button class="tab" type="button" role="tab" aria-selected={tab === 'milestones'} onclick={() => openTab('milestones')}>Milestones</button>
    <button class="tab" type="button" role="tab" aria-selected={tab === 'feed'} onclick={() => openTab('feed')}>Site feed</button>
    <button class="tab" type="button" role="tab" aria-selected={tab === 'ledger'} onclick={() => openTab('ledger')}>Ledger</button>
  </div>

  {#if tab === 'overview'}
    <section class="card">
      <div class="card-head">
        <h2>Overview</h2>
        {#if canManageProject && !editing && !locked}
          <Button size="small" onclick={startEditing}>Edit details</Button>
        {/if}
      </div>
      {#if locked && canManageProject}
        <p class="muted">A {projectStatusLabel(project.status).toLowerCase()} project is read-only. Change its status to edit it.</p>
      {/if}
      {#if editing && canManageProject}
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
                <input {id} value={project?.currency ?? ''} disabled />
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
      {#if canManageProject && !editing}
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
      {#if project.status === 'completed'}
        <div class="divider"></div>
        <div class="row">
          <p class="muted">This completed project can be handed over to the permanent asset vault.</p>
          {#if handedOverAssetId}
            <a class="btn btn-secondary" href="/assets/{handedOverAssetId}" data-nav>View in Asset Vault</a>
          {:else if canManageProject}
            <Button variant="primary" disabled={handingOver} onclick={handoverAsset}>Hand Over to Asset Vault</Button>
          {/if}
        </div>
      {/if}
    </section>
    <section class="card">
      <div class="card-head">
        <div>
          <h2>Invite to this project</h2>
          <p class="muted">Invite a developer or client to this project only.</p>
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
      {#if inviteTargets.length > 0}
        <form class="form-row" onsubmit={inviteToProject}>
          <Field label="Email">
            {#snippet children(id)}
              <input {id} type="email" bind:value={inviteEmail} required />
            {/snippet}
          </Field>
          <Field label="Role">
            {#snippet children(id)}
              <select {id} value={selectedInviteRole} onchange={(event) => (inviteRole = (event.currentTarget as HTMLSelectElement).value as ProjectInviteRole)}>
                {#each inviteTargets as target (target)}
                  <option value={target}>{roleLabel(target)}</option>
                {/each}
              </select>
            {/snippet}
          </Field>
          <Button type="submit" variant="primary" disabled={inviteBusy}>Invite</Button>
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
      {:else}
        <p class="muted">Only this project's developer or client can invite the counterpart.</p>
      {/if}
    </section>
  {:else if tab === 'milestones'}
    <section class="card">
      <div class="card-head">
        <h2>Milestones</h2>
        {#if canReport && !locked && !addingMilestone && editingMilestoneId === null}
          <Button size="small" onclick={() => openMilestoneForm(null)}>Add milestone</Button>
        {/if}
      </div>
      {#if milestones.length === 0 && !addingMilestone}
        <div class="empty">
          <strong>No milestones yet.</strong>
          {#if canReport}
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
                  {#if canReport && !locked}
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
  {:else if tab === 'ledger'}
    <section class="card">
      <div class="card-head">
        <div>
          <h2>Ledger</h2>
          <p class="muted">Payments and expenses, acknowledged by both sides.</p>
        </div>
        {#if canLedger}
          <Button variant="primary" onclick={() => (logOpen = !logOpen)}>
            {logOpen ? 'Close form' : 'Log payment'}
          </Button>
        {/if}
      </div>

      {#if summary}
        <div class="budget-panel">
          <div class="row">
            <h3>Milestone budgets</h3>
            <div class="row export-controls">
              <label class="export-toggle">
                <input type="checkbox" bind:checked={includeVoided} />
                Include voided
              </label>
              <Button size="small" disabled={exporting} onclick={() => downloadAudit('csv')}>Export CSV</Button>
              <Button size="small" disabled={exporting} onclick={() => downloadAudit('pdf')}>Download PDF</Button>
            </div>
          </div>
          {#if summary.milestones.length === 0}
            <p class="muted">No milestones to break down yet.</p>
          {:else}
            <div class="table-wrap">
              <table class="table budget-table">
                <thead>
                  <tr>
                    <th>Milestone</th>
                    <th class="num">Allocated</th>
                    <th class="num">Verified</th>
                    <th class="num">Pending</th>
                    <th class="num">Remaining</th>
                  </tr>
                </thead>
                <tbody>
                  {#each summary.milestones as milestone (milestone.milestoneId)}
                    <tr>
                      <td><strong>{milestone.sequenceOrder}. {milestone.title}</strong></td>
                      <td class="num">{milestone.allocatedBudget === null ? '—' : formatMoney(milestone.allocatedBudget, summary.currency)}</td>
                      <td class="num">{formatMoney(milestone.verifiedPaid, summary.currency)}</td>
                      <td class="num">{formatMoney(milestone.pendingAmount, summary.currency)}</td>
                      <td class={`num${milestone.remainingBudget !== null && isNegative(milestone.remainingBudget) ? ' kpi-negative' : ''}`}>{milestone.remainingBudget === null ? '—' : formatMoney(milestone.remainingBudget, summary.currency)}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
        </div>
        <div class="divider"></div>
      {/if}

      {#if logOpen && canLedger}
        <form class="post" onsubmit={submitLog}>
          <h3>Log payment</h3>
          <div class="form-row">
            <Field label="Direction">
              {#snippet children(id)}
                <select {id} bind:value={logDirection}>
                  <option value="payment_in">Payment in</option>
                  <option value="expense_out">Expense out</option>
                </select>
              {/snippet}
            </Field>
            <Field label={`Amount (${project.currency})`}>
              {#snippet children(id)}
                <input {id} bind:value={logAmount} inputmode="decimal" placeholder="500000.00" required />
              {/snippet}
            </Field>
            <Field label="Payment reference">
              {#snippet children(id)}
                <input {id} bind:value={logReference} maxlength="255" required />
              {/snippet}
            </Field>
          </div>
          <Field label="Description">
            {#snippet children(id)}
              <textarea {id} bind:value={logDescription} rows="2"></textarea>
            {/snippet}
          </Field>
          <div class="form-row">
            <Field label="Paid on">
              {#snippet children(id)}
                <input {id} type="date" bind:value={logPaidAt} required />
              {/snippet}
            </Field>
            <Field label="Milestone">
              {#snippet children(id)}
                <select {id} bind:value={logMilestoneId}>
                  <option value="">None</option>
                  {#each milestones as milestone (milestone.id)}
                    <option value={milestone.id}>{milestone.title}</option>
                  {/each}
                </select>
              {/snippet}
            </Field>
            <Field label="Receipt">
              {#snippet children(id)}
                <input {id} type="file" accept={acceptedUploadTypes.join(',')} bind:files={logProofFiles} />
              {/snippet}
            </Field>
          </div>
          <p class="muted">JPEG, PNG, WebP, or PDF. Up to 10 MB.</p>
          <div><Button type="submit" variant="primary" disabled={ledgerBusy}>Log payment</Button></div>
        </form>
        <div class="divider"></div>
      {/if}

      <div class="pills" role="group" aria-label="Filter transactions">
        {#each ledgerFilters as filter (filter.value)}
          <button class="pill" type="button" aria-pressed={ledgerFilter === filter.value} onclick={() => setLedgerFilter(filter.value)}>
            {filter.label}
          </button>
        {/each}
      </div>

      {#if !ledgerLoaded}
        <p class="muted">Loading ledger</p>
      {:else if transactions.length === 0}
        <div class="empty">
          <strong>No transactions here yet.</strong>
          {#if canLedger}
            <span>Select Log payment to record the first one.</span>
          {:else}
            <span>The ledger is empty for this filter.</span>
          {/if}
        </div>
      {:else}
        <ul class="ledger-list">
          {#each transactions as tx (tx.id)}
            <li class="ledger-item">
              <div class="row">
                <button class="ledger-link" type="button" onclick={() => openDetail(tx.id)}>
                  <strong>{transactionDirectionLabel(tx.direction)} · {formatMoney(tx.amount, tx.currency)}</strong>
                </button>
                <span class="badge badge-{tx.status}">
                  {#if tx.status === 'verified'}<Lock />{/if}
                  {transactionStatusLabel(tx.status)}
                </span>
              </div>
              <p class="muted">
                {tx.paymentReference} · {formatDate(tx.paidAt)} ·
                {tx.createdByRole === 'client' ? 'Logged by client' : 'Logged by developer'}
              </p>
              {#if tx.description}<p>{tx.description}</p>{/if}
              {#if tx.milestoneId && milestoneTitles.get(tx.milestoneId)}
                <p class="muted">Milestone: {milestoneTitles.get(tx.milestoneId)}</p>
              {/if}
              {#if tx.status === 'disputed' && tx.disputeReason}
                <p class="alert alert-error" role="alert">Dispute: {tx.disputeReason}</p>
              {/if}
              <div class="actions">
                <Button size="small" onclick={() => openDetail(tx.id)}>Open</Button>
                {#if tx.status === 'pending' && isCounterparty(tx)}
                  <Button size="small" disabled={ledgerBusy} onclick={() => verifyEntry(tx.id)}>Verify</Button>
                  <Button size="small" variant="danger" disabled={ledgerBusy} onclick={() => openDetail(tx.id, 'dispute')}>Dispute</Button>
                {/if}
                {#if tx.status === 'pending' && isCreator(tx)}
                  <Button size="small" variant="danger" disabled={ledgerBusy} onclick={() => voidEntry(tx.id)}>Void</Button>
                {/if}
                {#if tx.status === 'disputed' && isCreator(tx)}
                  <Button size="small" disabled={ledgerBusy} onclick={() => openDetail(tx.id, 'resubmit')}>Amend &amp; Resubmit</Button>
                {/if}
              </div>
            </li>
          {/each}
        </ul>
        {#if ledgerCursor}
          <div><Button size="small" onclick={loadMoreLedger} disabled={ledgerBusy}>Load more</Button></div>
        {/if}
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
      {#if canReport && !locked}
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
          {#if canReport}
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
                      {#if canReport && !locked}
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

  {#if detailLoading || detail}
    <button type="button" class="drawer-backdrop" aria-label="Close transaction detail" onclick={closeDetail}></button>
    <div class="drawer" role="dialog" aria-modal="true" aria-label="Transaction detail">
      {#if detailLoading && !detail}
        <p class="muted">Loading transaction</p>
      {:else if detail}
        <div class="drawer-head">
          <div>
            <h2>{transactionDirectionLabel(detail.direction)} · {formatMoney(detail.amount, detail.currency)}</h2>
            <p class="muted">{transactionStatusLabel(detail.status)} · {formatDate(detail.paidAt)}</p>
          </div>
          <Button size="small" variant="quiet" onclick={closeDetail}>Close</Button>
        </div>

        <dl class="dl">
          <dt>Payment reference</dt>
          <dd>{detail.paymentReference}</dd>
          <dt>Paid on</dt>
          <dd>{formatDate(detail.paidAt)}</dd>
          {#if detail.milestoneId}
            <dt>Milestone</dt>
            <dd>{milestoneTitles.get(detail.milestoneId) ?? detail.milestoneId}</dd>
          {/if}
          {#if detail.description}
            <dt>Description</dt>
            <dd>{detail.description}</dd>
          {/if}
          <dt>Logged by</dt>
          <dd>{detail.createdByRole === 'client' ? 'Client' : 'Developer'}</dd>
          {#if detail.acknowledgedByRole && detail.acknowledgedAt}
            <dt>Acknowledged by</dt>
            <dd>{detail.acknowledgedByRole === 'client' ? 'Client' : 'Developer'} · {formatDateTime(detail.acknowledgedAt)}</dd>
          {/if}
        </dl>

        {#if detail.disputeReason}
          <p class="alert alert-error" role="alert">Dispute: {detail.disputeReason}</p>
        {/if}

        {#if detail.proof}
          <div class="stack">
            <h3>Proof</h3>
            {#if detail.proof.contentType.startsWith('image/')}
              <img class="proof-preview" src={detail.proof.downloadUrl} alt={detail.proof.fileName} />
            {/if}
            <p>
              <a href={detail.proof.downloadUrl} download={detail.proof.fileName}>{detail.proof.fileName}</a>
              <span class="muted">{fileSizeLabel(detail.proof.fileSizeBytes)}</span>
            </p>
          </div>
        {/if}

        {#if canLedger}
          <div class="actions">
            {#if detail.status === 'pending' && isCounterparty(detail)}
              <Button disabled={ledgerBusy} onclick={verifyCurrent}>Verify</Button>
              <Button variant="danger" disabled={ledgerBusy} onclick={() => { disputeOpen = true; disputeReason = ''; }}>Dispute</Button>
            {/if}
            {#if detail.status === 'pending' && isCreator(detail)}
              <Button variant="danger" disabled={ledgerBusy} onclick={voidCurrent}>Void</Button>
            {/if}
            {#if detail.status === 'disputed' && isCreator(detail)}
              <Button disabled={ledgerBusy} onclick={resubmitCurrent}>Amend &amp; Resubmit</Button>
            {/if}
          </div>
        {/if}

        {#if disputeOpen && detail.status === 'pending' && isCounterparty(detail)}
          <form class="post" onsubmit={submitDispute}>
            <h3>Dispute payment</h3>
            <Field label="Why is this wrong?">
              {#snippet children(id)}
                <textarea {id} bind:value={disputeReason} rows="3" required></textarea>
              {/snippet}
            </Field>
            <div class="actions">
              <Button type="submit" variant="primary" disabled={ledgerBusy}>Submit dispute</Button>
              <Button size="small" variant="quiet" onclick={() => (disputeOpen = false)}>Cancel</Button>
            </div>
          </form>
        {/if}

        {#if resubmitOpen && detail.status === 'disputed' && isCreator(detail)}
          <form class="post" onsubmit={submitResubmit}>
            <h3>Amend &amp; resubmit</h3>
            <div class="form-row">
              <Field label="Amount">
                {#snippet children(id)}
                  <input {id} bind:value={resubmitAmount} inputmode="decimal" required />
                {/snippet}
              </Field>
              <Field label="Payment reference">
                {#snippet children(id)}
                  <input {id} bind:value={resubmitReference} maxlength="255" required />
                {/snippet}
              </Field>
            </div>
            <Field label="Description">
              {#snippet children(id)}
                <textarea {id} bind:value={resubmitDescription} rows="2"></textarea>
              {/snippet}
            </Field>
            <div class="form-row">
              <Field label="Paid on">
                {#snippet children(id)}
                  <input {id} type="date" bind:value={resubmitPaidAt} required />
                {/snippet}
              </Field>
              <Field label="New receipt (optional)">
                {#snippet children(id)}
                  <input {id} type="file" accept={acceptedUploadTypes.join(',')} bind:files={resubmitProof} />
                {/snippet}
              </Field>
            </div>
            <div class="actions">
              <Button type="submit" variant="primary" disabled={ledgerBusy}>Resubmit</Button>
              <Button size="small" variant="quiet" onclick={() => (resubmitOpen = false)}>Cancel</Button>
            </div>
          </form>
        {/if}

        <div>
          <h3>Audit trail</h3>
          <ol class="audit">
            {#each detail.events as event (event.id)}
              <li>
                <div class="row">
                  <strong>{transactionEventLabel(event.eventType)}</strong>
                  <span class="muted">{formatDateTime(event.createdAt)}</span>
                </div>
                <span class="muted">By {event.actorRole === 'client' ? 'client' : 'developer'}</span>
                {#if event.note}<p>{event.note}</p>{/if}
              </li>
            {/each}
          </ol>
        </div>
      {/if}
    </div>
  {/if}
{/if}
