import { afterEach, describe, expect, it } from 'vitest';
import { ApiError, api, useTransport } from './api';

const session = {
  token: 'tok',
  expires_at: '2027-01-01T00:00:00Z',
  user: { id: 'u1', email: 'ada@example.com', full_name: 'Ada', created_at: '2026-01-01T00:00:00Z' },
  memberships: [
    {
      id: 'm1',
      workspace_id: 'w1',
      workspace_name: 'Acme',
      workspace_slug: 'acme-abcd',
      workspace_owner_role: 'developer',
      role: 'workspace_admin',
      scope_type: 'workspace',
      scope_id: null,
    },
  ],
};

function transport(status: number, body: unknown, capture: { calls: { url: string; init: RequestInit }[] }) {
  useTransport(async (input, init) => {
    capture.calls.push({ url: String(input), init: init ?? {} });
    return new Response(status === 204 ? null : JSON.stringify(body), { status });
  });
}

afterEach(() => useTransport(globalThis.fetch));

describe('api client', () => {
  it('registers with the wire names and returns the session', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, session, capture);

    const signed = await api.register({
      email: 'ada@example.com',
      password: 'correct horse battery staple',
      fullName: 'Ada',
      workspaceName: 'Acme',
      startingRole: 'developer',
    });

    expect(signed.user.email).toBe('ada@example.com');
    expect(signed.memberships[0]).toEqual({
      id: 'm1',
      workspaceId: 'w1',
      workspaceName: 'Acme',
      workspaceSlug: 'acme-abcd',
      workspaceOwnerRole: 'developer',
      role: 'workspace_admin',
      scopeType: 'workspace',
      scopeId: null,
    });
    const [call] = capture.calls;
    expect(call.url).toBe('/api/v1/identity/register');
    expect(JSON.parse(String(call.init.body))).toEqual({
      email: 'ada@example.com',
      password: 'correct horse battery staple',
      full_name: 'Ada',
      workspace_name: 'Acme',
      starting_role: 'developer',
    });
    expect(call.init.credentials).toBe('same-origin');
  });

  it('loads the session from /me with a GET', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, session, capture);

    const context = await api.me();

    expect(context.user.email).toBe('ada@example.com');
    expect(capture.calls[0].url).toBe('/api/v1/identity/me');
    expect(capture.calls[0].init.method).toBe('GET');
  });

  it('accepts an invitation with the wire names and nothing else', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, session, capture);

    await api.accept({ token: 'tok', password: 'correct horse battery staple', fullName: 'Ada' });

    expect(capture.calls[0].url).toBe('/api/v1/identity/invitations/accept');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      token: 'tok',
      password: 'correct horse battery staple',
      full_name: 'Ada',
    });

    await api.accept({ token: 'tok' });
    expect(JSON.parse(String(capture.calls[1].init.body))).toEqual({ token: 'tok' });
  });

  it('turns the error contract into an ApiError', async () => {
    transport(403, { error: { code: 'forbidden', message: 'forbidden' } }, { calls: [] });

    const error = await api.me().catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(403);
    expect((error as ApiError).code).toBe('forbidden');
    expect((error as ApiError).message).toBe('forbidden');
  });

  it('reports a server that does not answer', async () => {
    useTransport(async () => {
      throw new TypeError('Failed to fetch');
    });

    const error = (await api.me().catch((e: unknown) => e)) as ApiError;
    expect(error.status).toBe(0);
    expect(error.code).toBe('network');
  });

  it('refuses a successful response of the wrong shape', async () => {
    transport(200, { token: 'tok' }, { calls: [] });

    const error = (await api.login({ email: 'a@b.c', password: 'x' }).catch((e: unknown) => e)) as ApiError;
    expect(error.code).toBe('bad_response');
  });

  it('sends scope_id only for a resource scope', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, { email: "x@y.z", ...session.memberships[0], token: "tok", status: "pending", invited_by: "u1", expires_at: "", created_at: "" }, capture);

    await api.invite('w1', { email: 'x@y.z', role: 'tenant', scopeType: 'asset', scopeId: 'p1' });
    await api.invite('w1', { email: 'x@y.z', role: 'client', scopeType: 'project', scopeId: 'p2' });

    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({ email: 'x@y.z', role: 'tenant', scope_type: 'asset', scope_id: 'p1' });
    expect(JSON.parse(String(capture.calls[1].init.body))).toEqual({ email: 'x@y.z', role: 'client', scope_type: 'project', scope_id: 'p2' });
    expect(capture.calls[0].url).toBe('/api/v1/identity/workspaces/w1/invitations');
    expect(capture.calls[0].init.method).toBe('POST');
  });

  it('revokes with a POST and returns nothing on a 204', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(204, null, capture);

    await api.revoke('w1', 'i1');

    expect(capture.calls[0].url).toBe('/api/v1/identity/workspaces/w1/invitations/i1/revoke');
    expect(capture.calls[0].init.method).toBe('POST');
  });
});

const project = {
  id: 'p1',
  workspace_id: 'w1',
  name: 'Lekki Villa',
  description: 'A duplex',
  location: 'Plot 7, Lekki',
  planned_budget: '1250000.00',
  currency: 'NGN',
  status: 'in_progress',
  start_date: '2026-01-15',
  target_completion_date: '2026-12-15',
  created_by: 'u1',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-02T00:00:00Z',
  milestones_total: 3,
  milestones_completed: 1,
};

const milestone = {
  id: 'm1',
  project_id: 'p1',
  title: 'Foundation',
  description: '',
  sequence_order: 1,
  allocated_budget: '25000.00',
  target_date: '2026-06-15',
  status: 'completed',
  completed_at: '2026-06-01T09:00:00Z',
  created_at: '2026-01-03T00:00:00Z',
  updated_at: '2026-06-01T09:00:00Z',
};

const media = {
  id: 'a1',
  progress_update_id: 'up1',
  file_name: 'site.png',
  content_type: 'image/png',
  file_size_bytes: 70,
  created_at: '2026-06-01T09:00:00Z',
  download_url: '/api/v1/projects/media/a1/download',
};

const update = {
  id: 'up1',
  project_id: 'p1',
  milestone_id: 'm1',
  author_user_id: 'u1',
  title: 'Week 4',
  body: 'Poured the foundation.',
  recorded_at: '2026-06-01T09:00:00Z',
  created_at: '2026-06-01T09:00:00Z',
  media: [media],
};

describe('projects api client', () => {
  it('creates a project with the wire names and keeps the counts', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, project, capture);

    const created = await api.projects.createProject('w1', {
      name: 'Lekki Villa',
      description: 'A duplex',
      location: 'Plot 7, Lekki',
      plannedBudget: '1250000.00',
      currency: 'NGN',
      startDate: '2026-01-15',
      targetCompletionDate: '2026-12-15',
    });

    expect(capture.calls[0].url).toBe('/api/v1/projects/workspaces/w1');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      name: 'Lekki Villa',
      description: 'A duplex',
      location: 'Plot 7, Lekki',
      planned_budget: '1250000.00',
      currency: 'NGN',
      start_date: '2026-01-15',
      target_completion_date: '2026-12-15',
    });
    expect(created).toEqual({
      id: 'p1',
      workspaceId: 'w1',
      name: 'Lekki Villa',
      description: 'A duplex',
      location: 'Plot 7, Lekki',
      plannedBudget: '1250000.00',
      currency: 'NGN',
      status: 'in_progress',
      startDate: '2026-01-15',
      targetCompletionDate: '2026-12-15',
      createdBy: 'u1',
      createdAt: '2026-01-01T00:00:00Z',
      updatedAt: '2026-01-02T00:00:00Z',
      milestonesTotal: 3,
      milestonesCompleted: 1,
    });
  });

  it('leaves optional fields out of a create', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, { ...project, description: '', location: null }, capture);

    await api.projects.createProject('w1', {
      name: 'X',
      plannedBudget: '1',
      currency: 'NGN',
      startDate: '2026-01-15',
      targetCompletionDate: '2026-12-15',
    });

    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      name: 'X',
      planned_budget: '1',
      currency: 'NGN',
      start_date: '2026-01-15',
      target_completion_date: '2026-12-15',
    });
  });

  it('sends only the changed fields of a patch, and null to clear', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, project, capture);

    await api.projects.updateProject('p1', { name: 'Lekki Villas', location: null, plannedBudget: '1500000.50' });
    await api.projects.updateProject('p1', { status: 'completed' });

    expect(capture.calls[0].url).toBe('/api/v1/projects/p1');
    expect(capture.calls[0].init.method).toBe('PATCH');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({ name: 'Lekki Villas', location: null, planned_budget: '1500000.50' });
    expect(JSON.parse(String(capture.calls[1].init.body))).toEqual({ status: 'completed' });
  });

  it('lists and reads with a GET', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, [project], capture);

    const listed = await api.projects.listProjects('w1');
    expect(listed[0].id).toBe('p1');
    expect(capture.calls[0].url).toBe('/api/v1/projects/workspaces/w1');
    expect(capture.calls[0].init.method).toBe('GET');

    transport(200, project, capture);
    await api.projects.getProject('p1');
    expect(capture.calls[1].url).toBe('/api/v1/projects/p1');
  });

  it('creates and patches a milestone with minor-unit decimal strings', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, milestone, capture);

    const created = await api.projects.createMilestone('p1', { title: 'Foundation', allocatedBudget: '25000', targetDate: '2026-06-15' });
    expect(capture.calls[0].url).toBe('/api/v1/projects/p1/milestones');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({ title: 'Foundation', allocated_budget: '25000', target_date: '2026-06-15' });
    expect(created).toEqual({
      id: 'm1',
      projectId: 'p1',
      title: 'Foundation',
      description: '',
      sequenceOrder: 1,
      allocatedBudget: '25000.00',
      targetDate: '2026-06-15',
      status: 'completed',
      completedAt: '2026-06-01T09:00:00Z',
      createdAt: '2026-01-03T00:00:00Z',
      updatedAt: '2026-06-01T09:00:00Z',
    });

    transport(200, milestone, capture);
    await api.projects.updateMilestone('p1', 'm1', { status: 'in_progress', allocatedBudget: null, sequenceOrder: 5 });
    expect(capture.calls[1].url).toBe('/api/v1/projects/p1/milestones/m1');
    expect(capture.calls[1].init.method).toBe('PATCH');
    expect(JSON.parse(String(capture.calls[1].init.body))).toEqual({ status: 'in_progress', allocated_budget: null, sequence_order: 5 });
  });

  it('lists milestones in the order the server sends them', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, [milestone, { ...milestone, id: 'm2', sequence_order: 2 }], capture);

    const listed = await api.projects.listMilestones('p1');
    expect(listed.map((m) => m.sequenceOrder)).toEqual([1, 2]);
    expect(capture.calls[0].url).toBe('/api/v1/projects/p1/milestones');
  });

  it('posts an update and pages the feed with only the query it was given', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    const page = { items: [update], next_cursor: 'abc' };
    transport(201, { ...update, media: [] }, capture);

    await api.projects.postUpdate('p1', { title: 'Week 4', body: 'Poured the foundation.', milestoneId: 'm1', recordedAt: '2026-06-01T09:00:00Z' });
    expect(capture.calls[0].url).toBe('/api/v1/projects/p1/updates');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      title: 'Week 4',
      body: 'Poured the foundation.',
      milestone_id: 'm1',
      recorded_at: '2026-06-01T09:00:00Z',
    });

    transport(200, page, capture);
    const first = await api.projects.listUpdates('p1', { limit: 20 });
    expect(capture.calls[1].url).toBe('/api/v1/projects/p1/updates?limit=20');
    expect(first.items[0].media[0].downloadUrl).toBe('/api/v1/projects/media/a1/download');
    expect(first.nextCursor).toBe('abc');

    transport(200, { items: [], next_cursor: null }, capture);
    const rest = await api.projects.listUpdates('p1', { limit: 20, cursor: 'abc', milestoneId: 'm1' });
    expect(capture.calls[2].url).toBe('/api/v1/projects/p1/updates?limit=20&cursor=abc&milestone_id=m1');
    expect(rest.nextCursor).toBeNull();

    transport(200, page, capture);
    await api.projects.listUpdates('p1', {});
    expect(capture.calls[3].url).toBe('/api/v1/projects/p1/updates');
  });

  it('uploads a file as multipart with one part named file and no JSON header', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    useTransport(async (input, init) => {
      capture.calls.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify(media), { status: 201 });
    });
    const file = new File([new Uint8Array([0x89, 0x50])], 'site.png', { type: 'image/png' });

    const stored = await api.projects.uploadMedia('p1', 'up1', file);

    expect(capture.calls[0].url).toBe('/api/v1/projects/p1/updates/up1/media');
    expect(capture.calls[0].init.method).toBe('POST');
    const headers = new Headers(capture.calls[0].init.headers);
    expect(headers.has('content-type')).toBe(false);
    const body = capture.calls[0].init.body as FormData;
    expect(body).toBeInstanceOf(FormData);
    expect([...body.keys()]).toEqual(['file']);
    expect(((body.get('file')) as File).name).toBe('site.png');
    expect(stored.fileName).toBe('site.png');
  });

  it('refuses a response of the wrong shape', async () => {
    transport(200, { token: 'tok' }, { calls: [] });
    const error = (await api.projects.getProject('p1').catch((e: unknown) => e)) as ApiError;
    expect(error.code).toBe('bad_response');

    transport(409, { error: { code: 'conflict', message: 'project is completed' } }, { calls: [] });
    const conflict = (await api.projects.createMilestone('p1', { title: 'x' }).catch((e: unknown) => e)) as ApiError;
    expect(conflict.status).toBe(409);
    expect(conflict.message).toBe('project is completed');
  });
});

describe('the ui reaches the three later features', () => {
  it('posts an update and its files in one multipart request', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    useTransport(async (input, init) => {
      capture.calls.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify(update), { status: 201 });
    });
    const site = new File([new Uint8Array([0x89, 0x50])], 'site.png', { type: 'image/png' });
    const plan = new File([new Uint8Array([0x25])], 'plan.pdf', { type: 'application/pdf' });

    const posted = await api.projects.postUpdate(
      'p1',
      { title: 'Week 5', body: 'Ring beam poured.', milestoneId: 'm1' },
      [site, plan],
    );

    expect(capture.calls).toHaveLength(1);
    expect(capture.calls[0].url).toBe('/api/v1/projects/p1/updates');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(new Headers(capture.calls[0].init.headers).has('content-type')).toBe(false);
    const body = capture.calls[0].init.body as FormData;
    expect([...body.keys()]).toEqual(['update', 'file', 'file']);
    const updatePart = body.get('update') as File;
    expect(updatePart.type).toBe('application/json');
    expect(JSON.parse(await updatePart.text())).toEqual({
      title: 'Week 5',
      body: 'Ring beam poured.',
      milestone_id: 'm1',
    });
    expect((body.getAll('file') as File[]).map((file) => [file.name, file.type])).toEqual([
      ['site.png', 'image/png'],
      ['plan.pdf', 'application/pdf'],
    ]);
    expect(posted.media[0].id).toBe('a1');
  });

  it('posts an update without files as JSON', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, { ...update, media: [] }, capture);

    await api.projects.postUpdate('p1', { title: 'Week 5', body: 'No photos today.' });

    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({ title: 'Week 5', body: 'No photos today.' });
  });

  it('sends a new order as the whole list with PUT', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, [milestone], capture);

    const listed = await api.projects.reorderMilestones('p1', ['m2', 'm1', 'm3']);

    expect(capture.calls[0].url).toBe('/api/v1/projects/p1/milestones/order');
    expect(capture.calls[0].init.method).toBe('PUT');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({ milestone_ids: ['m2', 'm1', 'm3'] });
    expect(listed[0].id).toBe('m1');
  });

  it('deletes an attachment with DELETE and returns nothing on a 204', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(204, null, capture);

    await api.projects.deleteMedia('a1');

    expect(capture.calls[0].url).toBe('/api/v1/projects/media/a1');
    expect(capture.calls[0].init.method).toBe('DELETE');
  });
});

const proof = {
  file_name: 'receipt.png',
  content_type: 'image/png',
  file_size_bytes: 70,
  download_url: '/api/v1/ledger/transactions/tx1/proof',
};

const transaction = {
  id: 'tx1',
  workspace_id: 'w1',
  scope_type: 'project',
  scope_id: 'p1',
  milestone_id: 'm1',
  amount: '500000.00',
  currency: 'NGN',
  direction: 'payment_in',
  payment_reference: 'BANK-REF-1',
  description: 'First transfer',
  paid_at: '2026-03-01',
  proof,
  status: 'pending',
  created_by_user_id: 'u1',
  created_by_role: 'client',
  acknowledged_by_user_id: null,
  acknowledged_by_role: null,
  acknowledged_at: null,
  dispute_reason: null,
  created_at: '2026-03-01T09:00:00Z',
  updated_at: '2026-03-01T09:00:00Z',
};

const ledgerEvent = {
  id: 'ev1',
  transaction_id: 'tx1',
  event_type: 'created',
  actor_user_id: 'u1',
  actor_role: 'client',
  note: null,
  created_at: '2026-03-01T09:00:00Z',
};

describe('ledger api client', () => {
  it('logs a transaction as JSON with the wire names', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, transaction, capture);

    const created = await api.ledger.logTransaction('p1', {
      amount: '500000.00',
      currency: 'NGN',
      direction: 'payment_in',
      paymentReference: 'BANK-REF-1',
      description: 'First transfer',
      paidAt: '2026-03-01',
      milestoneId: 'm1',
    });

    expect(capture.calls[0].url).toBe('/api/v1/ledger/projects/p1/transactions');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      amount: '500000.00',
      currency: 'NGN',
      direction: 'payment_in',
      payment_reference: 'BANK-REF-1',
      description: 'First transfer',
      paid_at: '2026-03-01',
      milestone_id: 'm1',
    });
    expect(created).toEqual({
      id: 'tx1',
      workspaceId: 'w1',
      scopeType: 'project',
      scopeId: 'p1',
      milestoneId: 'm1',
      amount: '500000.00',
      currency: 'NGN',
      direction: 'payment_in',
      paymentReference: 'BANK-REF-1',
      description: 'First transfer',
      paidAt: '2026-03-01',
      proof: { fileName: 'receipt.png', contentType: 'image/png', fileSizeBytes: 70, downloadUrl: '/api/v1/ledger/transactions/tx1/proof' },
      status: 'pending',
      createdByUserId: 'u1',
      createdByRole: 'client',
      acknowledgedByUserId: null,
      acknowledgedByRole: null,
      acknowledgedAt: null,
      disputeReason: null,
      createdAt: '2026-03-01T09:00:00Z',
      updatedAt: '2026-03-01T09:00:00Z',
    });
  });

  it('logs a transaction with a proof as one multipart request', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    useTransport(async (input, init) => {
      capture.calls.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify(transaction), { status: 201 });
    });
    const receipt = new File([new Uint8Array([0x89, 0x50])], 'receipt.png', { type: 'image/png' });

    await api.ledger.logTransaction(
      'p1',
      { amount: '500000.00', currency: 'NGN', direction: 'payment_in', paymentReference: 'BANK-REF-1', paidAt: '2026-03-01' },
      receipt,
    );

    expect(capture.calls[0].url).toBe('/api/v1/ledger/projects/p1/transactions');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(new Headers(capture.calls[0].init.headers).has('content-type')).toBe(false);
    const body = capture.calls[0].init.body as FormData;
    expect([...body.keys()]).toEqual(['transaction', 'proof']);
    const fields = body.get('transaction') as File;
    expect(fields.type).toBe('application/json');
    expect(JSON.parse(await fields.text())).toEqual({
      amount: '500000.00',
      currency: 'NGN',
      direction: 'payment_in',
      payment_reference: 'BANK-REF-1',
      paid_at: '2026-03-01',
    });
    expect(((body.get('proof')) as File).name).toBe('receipt.png');
  });

  it('lists with filters and a cursor, and reads the detail with its events', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, { items: [transaction], next_cursor: 'abc' }, capture);

    const page = await api.ledger.listTransactions('p1', { status: 'pending', direction: 'payment_in', milestoneId: 'm1', limit: 20, cursor: 'abc' });
    expect(capture.calls[0].url).toBe('/api/v1/ledger/projects/p1/transactions?status=pending&milestone_id=m1&direction=payment_in&limit=20&cursor=abc');
    expect(page.items[0].id).toBe('tx1');
    expect(page.nextCursor).toBe('abc');

    transport(200, { ...transaction, status: 'verified', events: [ledgerEvent] }, capture);
    const detail = await api.ledger.getTransaction('tx1');
    expect(capture.calls[1].url).toBe('/api/v1/ledger/transactions/tx1');
    expect(detail.status).toBe('verified');
    expect(detail.events[0]).toEqual({
      id: 'ev1',
      transactionId: 'tx1',
      eventType: 'created',
      actorUserId: 'u1',
      actorRole: 'client',
      note: null,
      createdAt: '2026-03-01T09:00:00Z',
    });
  });

  it('verifies, disputes, resubmits, and voids with the right methods and bodies', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, transaction, capture);

    await api.ledger.verifyTransaction('tx1');
    expect(capture.calls[0].url).toBe('/api/v1/ledger/transactions/tx1/verify');
    expect(capture.calls[0].init.method).toBe('POST');

    await api.ledger.disputeTransaction('tx1', 'wrong reference');
    expect(capture.calls[1].url).toBe('/api/v1/ledger/transactions/tx1/dispute');
    expect(capture.calls[1].init.method).toBe('POST');
    expect(JSON.parse(String(capture.calls[1].init.body))).toEqual({ reason: 'wrong reference' });

    await api.ledger.resubmitTransaction('tx1', { amount: '650000.00', paymentReference: 'BANK-REF-2', paidAt: '2026-03-02' });
    expect(capture.calls[2].url).toBe('/api/v1/ledger/transactions/tx1/resubmit');
    expect(capture.calls[2].init.method).toBe('PATCH');
    expect(JSON.parse(String(capture.calls[2].init.body))).toEqual({
      amount: '650000.00',
      payment_reference: 'BANK-REF-2',
      paid_at: '2026-03-02',
    });

    transport(200, transaction, capture);
    await api.ledger.voidTransaction('tx1');
    expect(capture.calls[3].url).toBe('/api/v1/ledger/transactions/tx1/void');
    expect(capture.calls[3].init.method).toBe('POST');
  });

  it('resubmits with a new proof as multipart', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    useTransport(async (input, init) => {
      capture.calls.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify({ ...transaction, status: 'pending' }), { status: 200 });
    });
    const receipt = new File([new Uint8Array([0x25, 0x50])], 'plan.pdf', { type: 'application/pdf' });

    await api.ledger.resubmitTransaction('tx1', { paymentReference: 'BANK-REF-3' }, receipt);

    expect(capture.calls[0].url).toBe('/api/v1/ledger/transactions/tx1/resubmit');
    expect(capture.calls[0].init.method).toBe('PATCH');
    const body = capture.calls[0].init.body as FormData;
    expect([...body.keys()]).toEqual(['resubmit', 'proof']);
    expect(JSON.parse(await ((body.get('resubmit')) as File).text())).toEqual({ payment_reference: 'BANK-REF-3' });
    expect(((body.get('proof')) as File).name).toBe('plan.pdf');
  });

  it('turns a dispute conflict into an ApiError', async () => {
    transport(409, { error: { code: 'conflict', message: 'the creator cannot verify their own transaction' } }, { calls: [] });
    const error = (await api.ledger.verifyTransaction('tx1').catch((e: unknown) => e)) as ApiError;
    expect(error.status).toBe(409);
    expect(error.code).toBe('conflict');
    expect(error.message).toBe('the creator cannot verify their own transaction');
  });
});

const budgetSummary = {
  currency: 'NGN',
  planned_budget: '1000000.00',
  verified_paid: '650000.00',
  pending_amount: '0.00',
  disputed_amount: '0.00',
  remaining_budget: '350000.00',
  percent_funded: 65,
  verified_count: 1,
  pending_count: 0,
  disputed_count: 0,
  voided_count: 0,
  milestones: [
    {
      milestone_id: 'm1',
      title: 'Foundation',
      sequence_order: 1,
      allocated_budget: '500000.00',
      verified_paid: '650000.00',
      pending_amount: '0.00',
      disputed_amount: '0.00',
      remaining_budget: '-150000.00',
    },
  ],
};

const auditPack = {
  project_name: 'Lekki Villa',
  project_location: 'Plot 7, Lekki',
  project_status: 'in_progress',
  generated_at: '2026-12-30T01:00:00Z',
  requested_by: 'Ada Client',
  summary: budgetSummary,
  transactions: [
    {
      transaction: {
        id: 't1',
        workspace_id: 'w1',
        scope_type: 'project',
        scope_id: 'p1',
        milestone_id: 'm1',
        amount: '650000.00',
        currency: 'NGN',
        direction: 'payment_in',
        payment_reference: 'BANK-REF-2',
        description: 'First, "corrected" transfer',
        paid_at: '2026-03-02',
        proof: null,
        status: 'verified',
        created_by_user_id: 'u1',
        created_by_role: 'client',
        acknowledged_by_user_id: 'u2',
        acknowledged_by_role: 'developer',
        acknowledged_at: '2026-03-03T10:00:00Z',
        dispute_reason: null,
        created_at: '2026-03-02T09:00:00Z',
        updated_at: '2026-03-03T10:00:00Z',
      },
      events: [
        {
          id: 'e1',
          transaction_id: 't1',
          event_type: 'created',
          actor_user_id: 'u1',
          actor_role: 'client',
          note: null,
          created_at: '2026-03-02T09:00:00Z',
        },
      ],
      created_by_name: 'Ada Client',
      acknowledged_by_name: 'Grace Developer',
    },
  ],
};

describe('ledger budget and audit pack api', () => {
  it('reads the budget summary with its milestone breakdown', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, budgetSummary, capture);

    const summary = await api.ledger.budgetSummary('p1');

    expect(capture.calls[0].url).toBe('/api/v1/ledger/projects/p1/summary');
    expect(capture.calls[0].init.method).toBe('GET');
    expect(summary.plannedBudget).toBe('1000000.00');
    expect(summary.verifiedPaid).toBe('650000.00');
    expect(summary.remainingBudget).toBe('350000.00');
    expect(summary.percentFunded).toBe(65);
    expect(summary.milestones[0]).toEqual({
      milestoneId: 'm1',
      title: 'Foundation',
      sequenceOrder: 1,
      allocatedBudget: '500000.00',
      verifiedPaid: '650000.00',
      pendingAmount: '0.00',
      disputedAmount: '0.00',
      remainingBudget: '-150000.00',
    });
  });

  it('reads the structured audit pack with names and events', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, auditPack, capture);

    const pack = await api.ledger.auditPack('p1');

    expect(capture.calls[0].url).toBe('/api/v1/ledger/projects/p1/audit-pack?include_voided=false');
    expect(capture.calls[0].init.method).toBe('GET');
    expect(pack.projectName).toBe('Lekki Villa');
    expect(pack.projectLocation).toBe('Plot 7, Lekki');
    expect(pack.projectStatus).toBe('in_progress');
    expect(pack.generatedAt).toBe('2026-12-30T01:00:00Z');
    expect(pack.requestedBy).toBe('Ada Client');
    expect(pack.summary.verifiedPaid).toBe('650000.00');
    expect(pack.summary.milestones[0].title).toBe('Foundation');
    expect(pack.transactions[0].transaction.paymentReference).toBe('BANK-REF-2');
    expect(pack.transactions[0].transaction.amount).toBe('650000.00');
    expect(pack.transactions[0].createdByName).toBe('Ada Client');
    expect(pack.transactions[0].acknowledgedByName).toBe('Grace Developer');
    expect(pack.transactions[0].events[0].eventType).toBe('created');
  });

  it('passes include_voided and status to the audit pack endpoint', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, auditPack, capture);

    await api.ledger.auditPack('p1', { includeVoided: true, status: 'verified' });

    expect(capture.calls[0].url).toBe('/api/v1/ledger/projects/p1/audit-pack?include_voided=true&status=verified');
    expect(capture.calls[0].init.method).toBe('GET');
  });

  it('turns an audit pack error into an ApiError', async () => {
    transport(409, { error: { code: 'conflict', message: 'transactions in USD do not match the project currency NGN' } }, { calls: [] });
    const error = (await api.ledger.auditPack('p1').catch((e: unknown) => e)) as ApiError;
    expect(error.status).toBe(409);
    expect(error.code).toBe('conflict');
  });
});

const assetWire = {
  id: 'a1',
  workspace_id: 'w1',
  source_type: 'project_handover',
  source_project_id: 'p1',
  name: 'Lekki Villa',
  asset_type: 'residential',
  location: 'Plot 7, Lekki',
  size: 240.5,
  bedrooms: 4,
  bathrooms: 3,
  status: 'active',
  import_batch_id: null,
  created_by_user_id: 'u1',
  handed_over_at: '2026-03-01T10:00:00Z',
  created_at: '2026-03-01T10:00:00Z',
  updated_at: '2026-03-01T10:00:00Z',
};

const documentWire = {
  id: 'd1',
  asset_id: 'a1',
  title: 'Manual',
  category: 'manual',
  expires_at: '2026-04-01',
  expiry_warning: true,
  visible_to_tenant: true,
  file_name: 'manual.pdf',
  content_type: 'application/pdf',
  file_size_bytes: 12,
  download_url: '/api/v1/assets/documents/d1/download',
  uploaded_by_user_id: 'u1',
  created_at: '2026-03-01T10:00:00Z',
  updated_at: '2026-03-01T10:00:00Z',
};

describe('assets api', () => {
  it('lists, reads, creates, updates, and hands over assets with wire names', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, assetWire, capture);
    expect((await api.assets.getAsset('a1')).assetType).toBe('residential');
    expect(capture.calls[0].url).toBe('/api/v1/assets/a1');
    expect(capture.calls[0].init.method).toBe('GET');

    capture.calls = [];
    transport(200, [assetWire], capture);
    const list = await api.assets.listAssets('w1');
    expect(capture.calls[0].url).toBe('/api/v1/assets/workspaces/w1');
    expect(list[0].sourceProjectId).toBe('p1');
    expect(list[0].size).toBe(240.5);
    expect(list[0].bedrooms).toBe(4);

    capture.calls = [];
    transport(201, assetWire, capture);
    await api.assets.createExternalAsset('w1', {
      name: 'Palm Court',
      assetType: 'commercial',
      location: 'VI',
      size: 120.5,
      bedrooms: 3,
      bathrooms: 2,
    });
    expect(capture.calls[0].url).toBe('/api/v1/assets/workspaces/w1/external');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      name: 'Palm Court',
      asset_type: 'commercial',
      location: 'VI',
      size: 120.5,
      bedrooms: 3,
      bathrooms: 2,
    });

    capture.calls = [];
    transport(201, assetWire, capture);
    await api.assets.handoverProject('p1');
    expect(capture.calls[0].url).toBe('/api/v1/assets/handover/p1');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({});

    capture.calls = [];
    transport(200, { asset_id: 'a1' }, capture);
    expect(await api.assets.projectAssetId('p1')).toBe('a1');
    expect(capture.calls[0].url).toBe('/api/v1/assets/projects/p1/asset');
    transport(200, { asset_id: null }, capture);
    expect(await api.assets.projectAssetId('p1')).toBeNull();

    capture.calls = [];
    transport(200, assetWire, capture);
    await api.assets.updateAsset('a1', { name: 'Renamed', status: 'maintenance', location: null });
    expect(capture.calls[0].url).toBe('/api/v1/assets/a1');
    expect(capture.calls[0].init.method).toBe('PATCH');
    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({
      name: 'Renamed',
      status: 'maintenance',
      location: null,
    });
  });

  it('lists, uploads, and deletes vault documents', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, [documentWire], capture);
    const docs = await api.assets.listDocuments('a1', 'manual');
    expect(capture.calls[0].url).toBe('/api/v1/assets/a1/documents?category=manual');
    expect(docs[0].expiryWarning).toBe(true);
    expect(docs[0].visibleToTenant).toBe(true);
    expect(docs[0].downloadUrl).toBe('/api/v1/assets/documents/d1/download');

    capture.calls = [];
    useTransport(async (input, init) => {
      capture.calls.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify(documentWire), { status: 201 });
    });
    await api.assets.uploadDocument(
      'a1',
      { title: 'Manual', category: 'manual', expiresAt: '2026-04-01', visibleToTenant: true },
      new File(['%PDF-1.7'], 'manual.pdf', { type: 'application/pdf' }),
    );
    expect(capture.calls[0].url).toBe('/api/v1/assets/a1/documents');
    expect(capture.calls[0].init.method).toBe('POST');
    const form = capture.calls[0].init.body as FormData;
    const meta = JSON.parse(await (form.get('document') as Blob).text());
    expect(meta).toEqual({
      title: 'Manual',
      category: 'manual',
      expires_at: '2026-04-01',
      visible_to_tenant: true,
    });
    expect((form.get('file') as File).name).toBe('manual.pdf');

    capture.calls = [];
    transport(204, null, capture);
    await api.assets.deleteDocument('d1');
    expect(capture.calls[0].url).toBe('/api/v1/assets/documents/d1');
    expect(capture.calls[0].init.method).toBe('DELETE');
  });
});

const importWire = {
  id: 'b1',
  batch_id: 'b1',
  workspace_id: 'w1',
  uploaded_by_user_id: 'u1',
  format: 'csv',
  original_file_name: 'assets.csv',
  file_size_bytes: 42,
  total_rows: 2,
  valid_count: 1,
  failed_count: 1,
  status: 'previewed',
  created_at: '2026-03-01T10:00:00Z',
  committed_at: null,
  download_url: '/api/v1/assets/imports/b1/download',
  errors: [{ row: 3, message: 'name must be 1 to 120 characters' }],
};

describe('assets import api', () => {
  it('uploads a CSV for dry-run preview as multipart file', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    useTransport(async (input, init) => {
      capture.calls.push({ url: String(input), init: init ?? {} });
      return new Response(JSON.stringify(importWire), { status: 201 });
    });
    const report = await api.assets.importAssets(
      'w1',
      new File(['name,asset_type\n'], 'assets.csv', { type: 'text/csv' }),
    );
    expect(capture.calls[0].url).toBe('/api/v1/assets/workspaces/w1/import');
    expect(capture.calls[0].init.method).toBe('POST');
    const form = capture.calls[0].init.body as FormData;
    expect((form.get('file') as File).name).toBe('assets.csv');
    expect(report.batchId).toBe('b1');
    expect(report.totalRows).toBe(2);
    expect(report.errors[0]).toEqual({ row: 3, message: 'name must be 1 to 120 characters' });
  });

  it('commits with skip_invalid and lists import history', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(200, { ...importWire, status: 'committed', committed_at: '2026-03-02T10:00:00Z' }, capture);
    const committed = await api.assets.commitImport('w1', 'b1', true);
    expect(capture.calls[0].url).toBe('/api/v1/assets/workspaces/w1/import/b1/commit?skip_invalid=true');
    expect(capture.calls[0].init.method).toBe('POST');
    expect(committed.status).toBe('committed');
    expect(committed.committedAt).toBe('2026-03-02T10:00:00Z');

    capture.calls = [];
    transport(200, [importWire], capture);
    const history = await api.assets.listImports('w1');
    expect(capture.calls[0].url).toBe('/api/v1/assets/workspaces/w1/imports');
    expect(capture.calls[0].init.method).toBe('GET');
    expect(history[0].downloadUrl).toBe('/api/v1/assets/imports/b1/download');
  });
});
