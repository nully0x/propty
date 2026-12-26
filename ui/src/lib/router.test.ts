import { describe, expect, it } from 'vitest';
import { resolve } from './router';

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

  it('sends every other path home', () => {
    expect(resolve('/nope', '')).toEqual({ name: 'home' });
    expect(resolve('/login/', '')).toEqual({ name: 'home' });
  });
});
