import { adminAccess, firstAdminPage } from '$lib/admin/access';
import type { components } from '$lib/api/schema';

export type Me = Pick<components['schemas']['MeResponse'], 'side' | 'studio_caps'> & {
	/** Sales CRM: sales capability keys (either grant). Absent in older callers: none. */
	sales_caps?: string[];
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

export interface NavLink {
	label: string;
	href: string;
	current: boolean;
	/** Shown only where there is room (not on a phone, where the account menu has it). */
	wide?: boolean;
}

/**
 * The menu in the top bar. A client has none. A Lead sees My work when they do work themselves
 * (the right to update their own work, or work assigned now). Admin is there for anyone who may
 * open an admin page, so the area is found from every page, not only from the account menu.
 * Anyone in the sales area sees "Sales" (after Schedule); a sales-only person sees only it.
 */
export function mainLinks(me: Me, path: string, hasWork: boolean): NavLink[] {
	const under = (p: string) => path === p || path.startsWith(`${p}/`);
	const work = { label: 'My work', href: '/my-work', current: under('/my-work') };
	const schedule = { label: 'Schedule', href: '/schedule', current: under('/schedule') };
	const sales = usesSales(me) ? [{ label: 'Sales', href: '/sales/today', current: under('/sales') }] : [];
	const adminPage = firstAdminPage(adminAccess(me.studio_caps));
	// The former admin area: Settings' Studio and System pages.
	const adminPages = ['/settings/people', '/settings/roles', '/settings/clients', '/settings/calendar', '/settings/health', '/settings/ai-helper', '/settings/audit'];
	const admin = adminPage ? [{ label: 'Admin', href: adminPage, current: adminPages.some(under), wide: true }] : [];
	const doesWork = hasWork || me.studio_caps.includes('work.status_own');
	switch (landing(me)) {
		case 'client':
			return [];
		case 'sales':
			return sales;
		case 'work':
			return [work, { label: 'Projects', href: '/projects', current: under('/projects') }, ...sales];
		case 'home':
			return [
				{ label: 'Home', href: '/', current: path === '/' || under('/projects') },
				...(me.studio_caps.includes('schedule.view_all') ? [schedule] : []),
				...sales,
				...(doesWork || work.current ? [work] : []),
				...admin
			];
	}
}
