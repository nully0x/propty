import type { AssetSourceType, AssetStatus, AssetType, DocumentCategory } from './api';

const assetTypeLabels: Record<AssetType, string> = {
  residential: 'Residential',
  commercial: 'Commercial',
  mixed_use: 'Mixed use',
  land: 'Land',
  unit: 'Unit',
};

export const assetTypes: AssetType[] = ['residential', 'commercial', 'mixed_use', 'land', 'unit'];

export function assetTypeLabel(type: AssetType): string {
  return assetTypeLabels[type];
}

const assetStatusLabels: Record<AssetStatus, string> = {
  active: 'Active',
  vacant: 'Vacant',
  occupied: 'Occupied',
  maintenance: 'Maintenance',
  archived: 'Archived',
};

export const assetStatuses: AssetStatus[] = ['active', 'vacant', 'occupied', 'maintenance', 'archived'];

export function assetStatusLabel(status: AssetStatus): string {
  return assetStatusLabels[status];
}

const sourceLabels: Record<AssetSourceType, string> = {
  project_handover: 'From Build',
  external_direct: 'External',
};

export function assetSourceLabel(source: AssetSourceType): string {
  return sourceLabels[source];
}

const categoryLabels: Record<DocumentCategory, string> = {
  blueprint: 'Blueprint',
  warranty: 'Warranty',
  manual: 'Manual',
  title_deed: 'Title deed',
  compliance_cert: 'Compliance certificate',
  handover_report: 'Handover report',
  other: 'Other',
};

export const documentCategories: DocumentCategory[] = [
  'blueprint',
  'warranty',
  'manual',
  'title_deed',
  'compliance_cert',
  'handover_report',
  'other',
];

export const operationalDocumentCategories: DocumentCategory[] = [
  'manual',
  'warranty',
  'compliance_cert',
];

export function documentCategoryLabel(category: DocumentCategory): string {
  return categoryLabels[category];
}
