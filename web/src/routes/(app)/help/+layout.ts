import type { LayoutLoad } from './$types';

/** Help is read: the reading width (UI redesign Part 2, rule 1). */
export const load: LayoutLoad = () => ({ width: 'read' as const });
