import { describe, expect, it } from 'vitest';
import {
  assetSourceLabel,
  assetStatusLabel,
  assetTypeLabel,
  documentCategoryLabel,
  operationalDocumentCategories,
} from './assets';

describe('asset labels', () => {
  it('names asset types, statuses, sources, and vault categories', () => {
    expect(assetTypeLabel('residential')).toBe('Residential');
    expect(assetTypeLabel('mixed_use')).toBe('Mixed use');
    expect(assetStatusLabel('maintenance')).toBe('Maintenance');
    expect(assetSourceLabel('project_handover')).toBe('From Build');
    expect(assetSourceLabel('external_direct')).toBe('External');
    expect(documentCategoryLabel('title_deed')).toBe('Title deed');
    expect(documentCategoryLabel('compliance_cert')).toBe('Compliance certificate');
  });

  it('limits property-manager operational categories to manual, warranty, and compliance certificates', () => {
    expect(operationalDocumentCategories).toEqual(['manual', 'warranty', 'compliance_cert']);
  });
});
