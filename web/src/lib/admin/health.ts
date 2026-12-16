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
import { ago, messageFor, WHO, type Level } from './server-help';
import { backupSentence, checkLabel, diskLabel, watchdogSentence } from './system-text';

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
	/** How serious, in one of three plain levels. */
	level: Level;
	/** What stops working, in a sentence an owner can weigh. */
	effect: string;
	/** Who can fix it, in words ("Whoever runs your server"). */
	who: string;
	/** The message for the person who runs the server, when it is theirs to fix. */
	copy?: string;
}

/** For what the server's owner fixes: the message to hand on (plain first, no setting names needed). */
const forServer = (what: string, ask: string): string => messageFor({ what, ask });

/** What stops working while a check fails, and how serious that is (a check kind is the API's). */
const CHECK_EFFECT: Record<string, { level: Level; effect: string; ask: string }> = {
	site: { level: 'now', effect: 'The portal may not be reachable for your team and your clients.', ask: 'Check that the portal and its web address are up, and restart them if not.' },
	database: { level: 'now', effect: 'Nothing can be saved or shown while the database is down.', ask: 'Check that the database is running and restart it if not.' },
	disk: { level: 'now', effect: 'Uploads and backups stop when the disk is full.', ask: 'Free some disk space or add more.' },
	backups: { level: 'now', effect: 'If something is lost, there may be no recent copy to restore from.', ask: 'Check why the backups are failing and run one by hand.' },
	archive: { level: 'soon', effect: 'A restore could only go back to the last backup, not to a chosen minute.', ask: 'Check why the log archive is failing.' },
	jobs: { level: 'soon', effect: 'Some uploaded files may not be prepared for review.', ask: 'Check the background workers are running.' },
	tls: { level: 'now', effect: 'Browsers will warn people that the site is not safe when its certificate runs out.', ask: 'Renew the site certificate.' },
	notifier: { level: 'soon', effect: 'Alerts about problems may not reach you.', ask: 'Check that alert email and WhatsApp are working.' }
};
const CHECK_OTHER = { level: 'soon' as Level, effect: 'Part of the portal may not work as it should.', ask: 'Check the part named above.' };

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
			out.push({
				id: 'watchdog',
				title: 'Nobody is watching the system',
				sentence: watchdogSentence(system.watchdog),
				level: 'soon',
				effect: 'Nothing is checking that the portal is healthy, so you will not be warned if something breaks. Everything works meanwhile.',
				who: WHO.server,
				copy: forServer(watchdogSentence(system.watchdog), 'Restart the portal\'s health check (the watchdog service) and check that it stays running.')
			});
		}
		for (const c of system.checks) {
			// The jobs have their own rows below; the watchdog is said above.
			if (c.ok || c.kind === 'watchdog' || (c.kind === 'jobs' && jobs.length > 0)) continue;
			const known = CHECK_EFFECT[c.kind] ?? CHECK_OTHER;
			const sentence = `${(c.detail || 'It is not working').replace(/[.\s]+$/, '')}. Since ${formatInstant(c.since)}.`;
			out.push({
				id: `check-${c.kind}`,
				title: `${checkLabel(c.kind)} has a problem`,
				sentence,
				level: known.level,
				effect: known.effect,
				who: WHO.server,
				copy: forServer(`${checkLabel(c.kind)} has a problem. ${sentence}`, known.ask)
			});
		}
		const failing = new Set(system.checks.filter((c) => !c.ok).map((c) => c.kind));
		for (const b of system.backups) {
			if (b.last_ok === false && !failing.has('backups')) {
				out.push({
					id: `backup-${b.kind}`,
					title: 'A backup failed',
					sentence: backupSentence(b),
					level: 'now',
					effect: 'If something goes wrong, the newest copy to restore from is older than it should be.',
					who: WHO.server,
					copy: forServer(backupSentence(b), 'Check why the backup failed and run one by hand.')
				});
			}
		}
		if (system.archive && system.archive.failed_count > 0 && !failing.has('archive')) {
			out.push({
				id: 'archive',
				title: 'Point-in-time recovery has gaps',
				sentence: `${count(system.archive.failed_count, 'segment', 'segments')} could not be archived.`,
				level: 'soon',
				effect: 'A restore could not go back to a chosen minute for the gaps, only to the last backup before them.',
				who: WHO.server,
				copy: forServer(`${count(system.archive.failed_count, 'segment', 'segments')} of the database log could not be archived.`, 'Check why archiving fails (disk, permissions) and fix it.')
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
			action: { kind: 'resume' },
			level: 'soon',
			effect: 'People get no notification emails until you resume it. Sign-in codes, in-app notices and WhatsApp still reach them.',
			who: 'You, once the bounced addresses are fixed'
		});
	}

	if (notify) {
		const failed = notify.failed_7d.reduce((n, f) => n + f.count, 0);
		if (failed > 0) {
			const by = notify.failed_7d.map((f) => `${f.count} by ${channelLabel(f.channel)} (${eventLabel(f.event)})`).join(', ');
			out.push({
				id: 'failed-messages',
				title: `${count(failed, 'message', 'messages')} did not go out`,
				sentence: `In the last 7 days: ${by}.`,
				level: 'soon',
				effect: 'Some people did not get a message they should have.',
				who: 'You, or whoever runs your server if it keeps happening',
				copy: forServer(`${count(failed, 'message', 'messages')} did not go out in the last 7 days: ${by}.`, 'Check the email and WhatsApp connections and the failed messages.')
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
					.join(' '),
				level: 'fyi',
				effect: 'They get no email or WhatsApp message from the portal. They still see everything inside it.',
				who: 'The person, or an Admin who edits their details'
			});
		}
	}

	for (const job of jobs) {
		out.push({
			id: `job-${job.id}`,
			title: `${jobKindLabel(job.kind)} stopped`,
			sentence: jobSentence(job),
			// A file that is itself the fault cannot be helped by running it again.
			action: job.file_fault ? undefined : { kind: 'replay', job },
			level: 'soon',
			effect: 'A file may not be ready for review: the version cannot be shared until it is.',
			who: job.file_fault ? 'Whoever uploaded the file' : 'You can try again; if it fails again, whoever runs your server',
			copy: job.file_fault ? undefined : forServer(`${jobKindLabel(job.kind)} stopped. ${jobSentence(job)}`, 'Find out why the background job fails and fix it.')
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
			setup: true,
			level: 'fyi',
			effect: 'If something is lost, there would be nothing to restore from.',
			who: WHO.server,
			copy: forServer(`There is no ${what} on record.`, 'Set up the backups and run one by hand to check it works.')
		});
	}
	if (system.archive && !system.archive.enabled && !failing.has('archive')) {
		out.push({
			id: 'archive-off',
			title: 'Point-in-time recovery is off',
			sentence: 'Log archiving is switched off, so a restore can only go back to the last backup.',
			setup: true,
			level: 'fyi',
			effect: 'A restore can only go back to the last backup, not to a chosen minute.',
			who: WHO.server,
			copy: forServer('Database log archiving is switched off.', 'Switch it on if you want to restore to any minute.')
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

/** How many problems the system's own report shows: the cheap read behind the dot on the initials
 *  (`GET /api/admin/system` is one query per table, the page's own first read). */
export function systemProblemCount(system: System): number {
	return faults(healthProblems({ system, jobs: [], notify: null }));
}

/** The problems in the order a page shows them: the most serious level first, each keeping its own order. */
export function bySeriousness(problems: Problem[]): { level: Level; problems: Problem[] }[] {
	return (['now', 'soon', 'fyi'] as const)
		.map((level) => ({ level, problems: problems.filter((p) => p.level === level) }))
		.filter((g) => g.problems.length > 0);
}

/** One line of the always-visible list: a part of the system and how it is, good, bad or switched off. */
export interface Part {
	id: string;
	label: string;
	state: 'ok' | 'bad' | 'off';
	text: string;
}

/** The parts in a short list ("Disk: 41% free", "Backups: last good one 2 hours ago"), so the owner sees at a
 *  glance that the rest is fine. Only what the reads gave: a part whose read is missing is left out. */
export function healthParts({ system, jobs, notify }: HealthInput, now: Date = new Date()): Part[] {
	const out: Part[] = [];
	if (system) {
		const failing = new Set(system.checks.filter((c) => !c.ok).map((c) => c.kind));
		out.push({
			id: 'check',
			label: 'Health check',
			state: system.watchdog.alive ? 'ok' : 'bad',
			text: system.watchdog.last_seen ? `last ran ${ago(new Date(system.watchdog.last_seen), now)}` : 'has not reported yet'
		});
		if (system.disks.length > 0) {
			const low = system.disks.reduce((a, b) => (b.free_percent < a.free_percent ? b : a));
			out.push({ id: 'disk', label: 'Disk', state: failing.has('disk') ? 'bad' : 'ok', text: `${low.free_percent}% free on the fullest (${diskLabel(low.name)})` });
		}
		const good = system.backups.map((b) => b.last_ok_at).filter((x): x is string => !!x).sort().at(-1);
		const failed = system.backups.some((b) => b.last_ok === false) || failing.has('backups');
		out.push({
			id: 'backups',
			label: 'Backups',
			state: failed ? 'bad' : good ? 'ok' : system.backups_expected ? 'bad' : 'off',
			text: good ? `last good one ${ago(new Date(good), now)}` : 'none recorded yet'
		});
		out.push({ id: 'jobs', label: 'File processing', state: jobs.length > 0 ? 'bad' : 'ok', text: jobs.length > 0 ? `${count(jobs.length, 'job', 'jobs')} stopped` : 'nothing stuck' });
	}
	if (notify) {
		out.push({
			id: 'email',
			label: 'Email',
			state: !notify.email.live ? 'off' : notify.email.paused ? 'bad' : 'ok',
			text: !notify.email.live ? 'off (test mode: nothing is sent)' : notify.email.paused ? 'paused' : 'on'
		});
		out.push({
			id: 'whatsapp',
			label: 'WhatsApp',
			state: notify.whatsapp.live ? 'ok' : 'off',
			text: notify.whatsapp.live ? 'on' : 'off (test mode: nothing is sent)'
		});
	}
	return out;
}

/** The problems a part of the list stands for (by the problems' ids). */
const PART_PROBLEMS: Record<string, (id: string) => boolean> = {
	check: (id) => id === 'watchdog',
	disk: (id) => id === 'check-disk',
	backups: (id) => id === 'check-backups' || id.startsWith('backup-') || id === 'backups-never' || id === 'archive' || id === 'archive-off' || id === 'check-archive',
	jobs: (id) => id === 'check-jobs' || id.startsWith('job-'),
	email: (id) => id === 'email-paused' || id === 'failed-messages' || id === 'unreachable' || id === 'check-email'
};

/**
 * UX 2.5: one scale on the page. A part that is not fine takes the word and colour of its most
 * serious problem card ("Act now", "Soon", "For information", as Setup says them), so the list
 * and the cards never disagree. `null`: fine or switched off.
 */
export function partLevel(part: Part, problems: readonly Problem[]): Level | null {
	if (part.state !== 'bad') return null;
	const mine = PART_PROBLEMS[part.id];
	const levels = problems.filter((p) => mine?.(p.id)).map((p) => p.level);
	return levels.includes('now') ? 'now' : levels.includes('soon') ? 'soon' : levels.includes('fyi') ? 'fyi' : 'soon';
}
