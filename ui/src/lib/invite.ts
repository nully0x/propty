export type Role = 'developer' | 'client' | 'property_manager' | 'tenant';
export type ScopeType = 'workspace' | 'property';

export interface InviteTarget {
  role: Role;
  scopes: ScopeType[];
}

const matrix: Partial<Record<Role, Partial<Record<Role, ScopeType[]>>>> = {
  developer: { client: ['workspace'] },
  client: {
    developer: ['workspace'],
    property_manager: ['workspace', 'property'],
    tenant: ['property'],
  },
  property_manager: { tenant: ['property'] },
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
  property: 'one property',
};

export function scopeLabel(scope: ScopeType): string {
  return scopeLabels[scope];
}
