/** My work's shapes, from the API contract (`npm run gen:api`). */
import type { components } from '$lib/api/schema';

export type WorkView = components['schemas']['WorkView'];
export type WorkGroupView = components['schemas']['WorkGroupView'];
/**
 * `is_placeholder`: the dates come from the template, not from anyone (the API adds it; coded
 * as optional so this works before and after it lands).
 */
export type WorkItemData = components['schemas']['WorkItem'] & { is_placeholder?: boolean };
