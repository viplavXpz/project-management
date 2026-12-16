/** UX 10.1: the words under a name in every people picker: role, a freelancer's last day, how busy. */
import { formatDayWithWeekday } from '$lib/schedule/dates';
import type { Person } from './types';

export function personHint(p: Person): string {
	const parts: string[] = [];
	if (p.role_name) parts.push(p.role_name);
	if (p.access_ends_on) parts.push(`until ${formatDayWithWeekday(p.access_ends_on)}`);
	if (p.busy_days === 0) parts.push('free this week');
	else if (p.busy_days != null) parts.push(`busy ${p.busy_days} of 5 days`);
	return parts.join(' · ');
}
