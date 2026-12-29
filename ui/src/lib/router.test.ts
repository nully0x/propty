import { describe, expect, it } from 'vitest';
import { resolve } from './router';

const id = '018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11';

describe('routes', () => {
  it('maps the app paths to pages', () => {
    expect(resolve('/', '')).toEqual({ name: 'home' });
    expect(resolve('/signup', '')).toEqual({ name: 'signup' });
    expect(resolve('/login', '')).toEqual({ name: 'login', next: null });
    expect(resolve('/login', '?next=%2Faccept%3Ftoken%3Dt1')).toEqual({ name: 'login', next: '/accept?token=t1' });
    expect(resolve('/account', '')).toEqual({ name: 'account' });
  });

  it('reads the invite token from the query string', () => {
    expect(resolve('/accept', '?token=abc_123')).toEqual({ name: 'accept', token: 'abc_123' });
    expect(resolve('/accept', '')).toEqual({ name: 'accept', token: null });
  });

  it('maps the workspace project list and one project by id', () => {
    expect(resolve(`/workspaces/${id}/projects`, '')).toEqual({ name: 'projects', workspaceId: id });
    expect(resolve(`/projects/${id}`, '?tab=milestones')).toEqual({ name: 'project', projectId: id });
  });

  it('sends malformed project paths home', () => {
    for (const path of [
      '/projects',
      '/projects/',
      '/projects/not-a-uuid',
      `/projects/${id}/milestones`,
      `/projects/${id.toUpperCase()}`,
      '/workspaces',
      `/workspaces/${id}`,
      `/workspaces/${id}/projects/`,
      '/workspaces/x/projects',
    ]) {
      expect(resolve(path, ''), path).toEqual({ name: 'home' });
    }
  });

  it('sends every other path home', () => {
    expect(resolve('/nope', '')).toEqual({ name: 'home' });
    expect(resolve('/login/', '')).toEqual({ name: 'home' });
  });
});
