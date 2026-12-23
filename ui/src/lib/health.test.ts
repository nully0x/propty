import { describe, expect, it } from 'vitest';
import { checkHealth, type Fetch } from './health';

function responds(body: string, status = 200): Fetch {
  return async () => new Response(body, { status });
}

function failsWith(error: Error): Fetch {
  return async () => {
    throw error;
  };
}

function hangs(): Fetch {
  return (_, init) =>
    new Promise<Response>((_, reject) => {
      init?.signal?.addEventListener('abort', () => reject(init.signal?.reason));
    });
}

describe('checkHealth', () => {
  it('is healthy on a 200 with status "ok"', async () => {
    await expect(checkHealth(responds('{"status":"ok"}'))).resolves.toEqual({ kind: 'healthy' });
  });

  it('reports another status text as unhealthy', async () => {
    await expect(checkHealth(responds('{"status":"degraded"}'))).resolves.toEqual({
      kind: 'unhealthy',
      detail: 'degraded',
    });
  });

  it('reports a non-200 as unhealthy with the status code', async () => {
    await expect(checkHealth(responds('{}', 503))).resolves.toEqual({
      kind: 'unhealthy',
      detail: 'HTTP 503',
    });
  });

  it('is unreachable on a 200 whose body has no status string', async () => {
    for (const body of ['{"status":1}', '{}', '[1]', 'not json']) {
      await expect(checkHealth(responds(body)), body).resolves.toEqual({
        kind: 'unreachable',
        cause: 'bad_response',
      });
    }
  });

  it('is unreachable when the connection fails', async () => {
    await expect(checkHealth(failsWith(new TypeError('Failed to fetch')))).resolves.toEqual({
      kind: 'unreachable',
      cause: 'network',
    });
  });

  it('is unreachable when the request times out', async () => {
    await expect(checkHealth(failsWith(new DOMException('aborted', 'TimeoutError')))).resolves.toEqual({
      kind: 'unreachable',
      cause: 'timeout',
    });
  });

  it('gives up after the timeout', async () => {
    await expect(checkHealth(hangs(), 20)).resolves.toEqual({
      kind: 'unreachable',
      cause: 'timeout',
    });
  });

  it('asks for the health route and skips the cache', async () => {
    let asked: [string, RequestInit | undefined] | undefined;
    const recording: Fetch = async (input, init) => {
      asked = [input, init];
      return new Response('{"status":"ok"}');
    };

    await checkHealth(recording);

    expect(asked?.[0]).toBe('/api/v1/health');
    expect(asked?.[1]?.cache).toBe('no-store');
    expect(asked?.[1]?.signal).toBeInstanceOf(AbortSignal);
  });
});
