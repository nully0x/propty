export type Health =
  | { kind: 'healthy' }
  | { kind: 'unhealthy'; detail: string }
  | { kind: 'unreachable'; cause: 'timeout' | 'network' | 'bad_response' };

export const HEALTH_PATH = '/api/v1/health';

export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

const TIMEOUT_MS = 5000;

/** Never rejects: every failure becomes a `Health`. */
export async function checkHealth(
  fetch: Fetch = globalThis.fetch,
  timeoutMs = TIMEOUT_MS,
): Promise<Health> {
  try {
    const response = await fetch(HEALTH_PATH, {
      signal: AbortSignal.timeout(timeoutMs),
      cache: 'no-store',
    });
    if (response.status !== 200) {
      return { kind: 'unhealthy', detail: `HTTP ${response.status}` };
    }
    const status = readStatus(await response.json());
    if (status === null) {
      return { kind: 'unreachable', cause: 'bad_response' };
    }
    return status === 'ok' ? { kind: 'healthy' } : { kind: 'unhealthy', detail: status };
  } catch (error) {
    return unreachable(error);
  }
}

function readStatus(body: unknown): string | null {
  if (typeof body !== 'object' || body === null || !('status' in body)) {
    return null;
  }
  const status: unknown = body.status;
  return typeof status === 'string' ? status : null;
}

function unreachable(error: unknown): Health {
  if (error instanceof Error && error.name === 'TimeoutError') {
    return { kind: 'unreachable', cause: 'timeout' };
  }
  if (error instanceof SyntaxError) {
    return { kind: 'unreachable', cause: 'bad_response' };
  }
  return { kind: 'unreachable', cause: 'network' };
}
