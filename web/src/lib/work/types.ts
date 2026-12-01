/** My work's shapes, from the API contract (`npm run gen:api`). */
import type { components } from '$lib/api/schema';

export type WorkView = components['schemas']['WorkView'];
export type WorkGroupView = components['schemas']['WorkGroupView'];
export type WorkItemData = components['schemas']['WorkItem'];
export type WorkFixData = components['schemas']['WorkFix'];
