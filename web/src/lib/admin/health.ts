/**
 * What the Health page says (redesign spec 4, 5): "All fine", or exactly what is wrong, one row
 * each, with the button that helps where there is one. Pure, so it is unit-tested; the page only
 * draws it. Everything here comes from the three existing admin reads (system, background jobs,
 * notification status): nothing new on the server.
 */
import type { components } from '$lib/api/schema';
import { formatInstant } from '$lib/format';
import type { JobView } from '$lib/media/types';
import { jobKindLabel, splitJobError } from '$lib/project/files';
import { failureSentence } from './errors';
import { channelLabel, eventLabel, unreachableReasons } from './notify-text';
import { backupSentence, checkLabel, watchdogSentence } from './system-text';

type System = components['schemas']['SystemView'];
type Notify = components['schemas']['AdminNotifyView'];

export type ProblemAction = { kind: 'replay'; job: JobView } | { kind: 'resume' };

export interface Problem {
	id: string;
	title: string;
	/** One sentence: what happened and what it means. */
	sentence: string;
	action?: ProblemAction;
	/** Nothing broke: it was never set up. Said calmly, and without the mark on the initials. */
	setup?: boolean;
}

export interface HealthInput {
	system: System | null;
	jobs: JobView[];
	notify: Notify | null;
}

/** "1 message", "3 messages". */
function count(n: number, one: string, many: string): string {
	return `${n} ${n === 1 ? one : many}`;
}

/** A stopped job in words: what to do about it. */
export function jobSentence(job: JobView): string {
	if (job.file_fault) {
		return `The file itself is the problem, so trying again would fail the same way. ${failureSentence(splitJobError(job.last_error).code)}`;
	}
	return job.status === 'dead'
		? 'It failed on every attempt and will not run again on its own.'
		: 'It stopped because of a fault that trying again would not fix. Fix the cause first.';
}

/** The problems, most urgent first (the system, then email, then jobs). */
export function healthProblems({ system, jobs, notify }: HealthInput): Problem[] {
	const out: Problem[] = [];

	if (system) {
		if (!system.watchdog.alive) {
			out.push({ id: 'watchdog', title: 'Nobody is watching the system', sentence: watchdogSentence(system.watchdog) });
		}
		for (const c of system.checks) {
			// The jobs have their own rows below; the watchdog is said above.
			if (c.ok || c.kind === 'watchdog' || (c.kind === 'jobs' && jobs.length > 0)) continue;
			out.push({
				id: `check-${c.kind}`,
				title: `${checkLabel(c.kind)} has a problem`,
				sentence: `${(c.detail || 'It is not working').replace(/[.\s]+$/, '')}. Since ${formatInstant(c.since)}.`
			});
		}
		const failing = new Set(system.checks.filter((c) => !c.ok).map((c) => c.kind));
		for (const b of system.backups) {
			if (b.last_ok === false && !failing.has('backups')) {
				out.push({ id: `backup-${b.kind}`, title: 'A backup failed', sentence: backupSentence(b) });
			}
		}
		if (system.archive && system.archive.failed_count > 0 && !failing.has('archive')) {
			out.push({
				id: 'archive',
				title: 'Point-in-time recovery has gaps',
				sentence: `${count(system.archive.failed_count, 'segment', 'segments')} could not be archived.`
			});
		}
	}

	if (system?.backups_expected) out.push(...missingSafety(system));

	if (notify?.email.paused) {
		const p = notify.email.paused;
		out.push({
			id: 'email-paused',
			title: 'Notification email is paused',
			sentence: `Paused since ${formatInstant(p.since)}. ${p.reason ? `${p.reason}. ` : ''}Sign-in codes are not affected. People still get in-app notices and WhatsApp messages.`,
			action: { kind: 'resume' }
		});
	}

	if (notify) {
		const failed = notify.failed_7d.reduce((n, f) => n + f.count, 0);
		if (failed > 0) {
			const by = notify.failed_7d.map((f) => `${f.count} by ${channelLabel(f.channel)} (${eventLabel(f.event)})`).join(', ');
			out.push({
				id: 'failed-messages',
				title: `${count(failed, 'message', 'messages')} did not go out`,
				sentence: `In the last 7 days: ${by}.`
			});
		}
		const people = notify.people ?? [];
		if (people.length > 0) {
			out.push({
				id: 'unreachable',
				title: `${count(people.length, 'person cannot', 'people cannot')} be reached`,
				sentence: people
					.slice(0, 3)
					.map((p) => `${p.name}: ${unreachableReasons(p)[0] ?? 'cannot be reached'}`)
					.join(' ')
			});
		}
	}

	for (const job of jobs) {
		out.push({
			id: `job-${job.id}`,
			title: `${jobKindLabel(job.kind)} stopped`,
			sentence: jobSentence(job),
			// A file that is itself the fault cannot be helped by running it again.
			action: job.file_fault ? undefined : { kind: 'replay', job }
		});
	}
	return out;
}

/** Never made, never switched on: no alarm, but not "All fine" either. */
function missingSafety(system: System): Problem[] {
	const out: Problem[] = [];
	const failing = new Set(system.checks.filter((c) => !c.ok).map((c) => c.kind));
	const never = (kind: string) => !system.backups.some((b) => b.kind === kind && b.last_at);
	const dump = never('dump');
	const base = never('base');
	if ((dump || base) && !failing.has('backups')) {
		const what = dump && base ? 'nightly dump or base backup' : dump ? 'nightly dump' : 'base backup';
		out.push({
			id: 'backups-never',
			title: dump && base ? 'No backup was made yet' : `No ${what} was made yet`,
			sentence: `There is no ${what} on record. Everything works; set up the backups before you rely on this system.`,
			setup: true
		});
	}
	if (system.archive && !system.archive.enabled && !failing.has('archive')) {
		out.push({
			id: 'archive-off',
			title: 'Point-in-time recovery is off',
			sentence: 'WAL archiving is switched off, so a restore can only go back to the last backup.',
			setup: true
		});
	}
	return out;
}

/** The problems that are faults, not things never set up: what the mark on the initials counts. */
export const faults = (problems: Problem[]): number => problems.filter((p) => !p.setup).length;

/** The verdict that is the page's title. */
export function verdict(problems: number, setup = 0): string {
	if (problems > 0 && problems === setup) return `Working, ${count(setup, 'thing', 'things')} to set up`;
	if (problems === 0) return 'All fine';
	return problems === 1 ? '1 thing needs you' : `${problems} things need you`;
}

/** The account menu's entry: "Admin" or "Admin, 2 problems". */
export function adminMenuLabel(problems: number | null): string {
	if (!problems) return 'Admin';
	return `Admin, ${problems} ${problems === 1 ? 'problem' : 'problems'}`;
}

/** How many problems the system's own report shows: the cheap read behind the dot on the initials
 *  (`GET /api/admin/system` is one query per table, the page's own first read). */
export function systemProblemCount(system: System): number {
	return faults(healthProblems({ system, jobs: [], notify: null }));
}
