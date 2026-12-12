import { adminAccess, firstAdminPage } from '$lib/admin/access';
import type { components } from '$lib/api/schema';

export type Me = Pick<components['schemas']['MeResponse'], 'side' | 'studio_caps'> & {
	/** Sales CRM: sales capability keys (either grant). Absent in older callers: none. */
	sales_caps?: string[];
	/** Set while an Admin views the app as this person (a read-only preview). */
	preview_of?: unknown;
};

/** Whether the person works in the sales area (sales CRM). */
export function usesSales(me: Me): boolean {
	return me.side === 'studio' && (me.sales_caps ?? []).includes('sales.use');
}

/** Where a person lands (redesign spec 4). Someone who plans or runs the studio: the studio home.
 *  Everyone else on the studio side (artists, freelancers): My work. Someone in the sales area
 *  with no studio role at all: the sales area. */
export function landing(me: Me): 'client' | 'home' | 'work' | 'sales' {
	if (me.side !== 'studio') return 'client';
	if (me.studio_caps.length === 0 && usesSales(me)) return 'sales';
	const runs = ['project.create', 'schedule.view_all'].some((c) => me.studio_caps.includes(c));
	return runs || firstAdminPage(adminAccess(me.studio_caps)) ? 'home' : 'work';
}
