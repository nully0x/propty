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
      role: 'developer',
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
      role: 'developer',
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

  it('sends scope_id only for a property scope', async () => {
    const capture = { calls: [] as { url: string; init: RequestInit }[] };
    transport(201, { email: "x@y.z", ...session.memberships[0], token: "tok", status: "pending", invited_by: "u1", expires_at: "", created_at: "" }, capture);

    await api.invite('w1', { email: 'x@y.z', role: 'tenant', scopeType: 'property', scopeId: 'p1' });
    await api.invite('w1', { email: 'x@y.z', role: 'client', scopeType: 'workspace' });

    expect(JSON.parse(String(capture.calls[0].init.body))).toEqual({ email: 'x@y.z', role: 'tenant', scope_type: 'property', scope_id: 'p1' });
    expect(JSON.parse(String(capture.calls[1].init.body))).toEqual({ email: 'x@y.z', role: 'client', scope_type: 'workspace' });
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
