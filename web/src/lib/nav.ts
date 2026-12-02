import { adminAccess, firstAdminPage } from '$lib/admin/access';
import type { components } from '$lib/api/schema';

type Me = Pick<components['schemas']['MeResponse'], 'side' | 'studio_caps'>;

/** Where a person lands (redesign spec 4). Someone who plans or runs the studio: the studio home.
 *  Everyone else on the studio side (artists, freelancers): My work. */
export function landing(me: Me): 'client' | 'home' | 'work' {
	if (me.side !== 'studio') return 'client';
	const runs = ['project.create', 'schedule.view_all'].some((c) => me.studio_caps.includes(c));
	return runs || firstAdminPage(adminAccess(me.studio_caps)) ? 'home' : 'work';
}

export interface NavLink {
	label: string;
	href: string;
	current: boolean;
}

/** The menu in the top bar. A client has none. A Lead sees My work only with work of their own. */
export function mainLinks(me: Me, path: string, hasWork: boolean): NavLink[] {
	const under = (p: string) => path === p || path.startsWith(`${p}/`);
	const work = { label: 'My work', href: '/my-work', current: under('/my-work') };
	const schedule = { label: 'Schedule', href: '/schedule', current: under('/schedule') };
	switch (landing(me)) {
		case 'client':
			return [];
		case 'work':
			return [work, { label: 'Projects', href: '/projects', current: under('/projects') }];
		case 'home':
			return [
				{ label: 'Home', href: '/', current: path === '/' || under('/projects') },
				...(me.studio_caps.includes('schedule.view_all') ? [schedule] : []),
				...(hasWork || work.current ? [work] : [])
			];
	}
}
