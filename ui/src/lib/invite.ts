export type Role = 'workspace_admin' | 'developer' | 'client' | 'property_manager' | 'tenant';
export type ScopeType = 'workspace' | 'project' | 'asset';

export interface InviteTarget {
  role: Role;
  scopes: ScopeType[];
}

const matrix: Partial<Record<Role, Partial<Record<Role, ScopeType[]>>>> = {
  workspace_admin: {
    developer: ['project'],
    client: ['project', 'asset'],
    property_manager: ['asset'],
    tenant: ['asset'],
  },
  developer: { client: ['project'] },
  client: {
    developer: ['project'],
    property_manager: ['asset'],
    tenant: ['asset'],
  },
  property_manager: { tenant: ['asset'] },
};

/** The scopes in which `caller` may invite `target`, or null when never. Mirrors the server matrix. */
export function scopeTypesFor(caller: Role, target: Role): ScopeType[] | null {
  return matrix[caller]?.[target] ?? null;
}

export function inviteTargets(caller: Role): InviteTarget[] {
  const order: Role[] = ['developer', 'client', 'property_manager', 'tenant'];
  return order
    .map((role) => ({ role, scopes: scopeTypesFor(caller, role) }))
    .filter((target): target is InviteTarget => target.scopes !== null);
}

const labels: Record<Role, string> = {
  workspace_admin: 'Workspace owner',
  developer: 'Developer',
  client: 'Client',
  property_manager: 'Property manager',
  tenant: 'Tenant',
};

export function roleLabel(role: Role): string {
  return labels[role];
}

const scopeLabels: Record<ScopeType, string> = {
  workspace: 'the whole workspace',
  project: 'one project',
  asset: 'one asset',
};

export function scopeLabel(scope: ScopeType): string {
  return scopeLabels[scope];
}
