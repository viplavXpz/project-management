/** My work's shapes, from the API contract (`npm run gen:api`). */
import type { components } from '$lib/api/schema';
import type { HandedOver } from './pass-on-rules';

export type WorkView = components['schemas']['WorkView'];
export type WorkGroupView = components['schemas']['WorkGroupView'];
export type WorkItemData = components['schemas']['WorkItem'];
/** `handed_over` comes with the server's hand-over merge: who gave it over, and why. */
export type WorkFixData = components['schemas']['WorkFix'] & { handed_over?: HandedOver | null };
