/** Plain sentences for the Admin System page (Plan 8 H7). */
import type { components } from '$lib/api/schema';
import { formatInstant } from '$lib/format';
import { ago } from './server-help';

type Check = components['schemas']['SystemCheckView'];
type Backup = components['schemas']['BackupView'];
type Archive = components['schemas']['ArchiveView'];
type Watchdog = components['schemas']['WatchdogView'];

/** How many test alerts one person may send an hour (`TEST_ALERTS_PER_HOUR`). */
export const TEST_ALERTS_PER_HOUR = 3;

/** 1536 is "1.5 KiB": the unit a person reads, one decimal. */
export function bytesText(n: number): string {
	const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
	let value = n;
	let i = 0;
	while (value >= 1024 && i < units.length - 1) {
		value /= 1024;
		i += 1;
	}
	return i === 0 ? `${n} B` : `${value.toFixed(1)} ${units[i]}`;
}

const CHECKS: Record<string, string> = {
	site: 'Site (API and web)',
	database: 'Database',
	disk: 'Disk space',
	backups: 'Backups',
	archive: 'Log archive (restore to any minute)',
	jobs: 'Background jobs',
	tls: 'Certificate',
	notifier: 'Alert delivery',
	watchdog: 'Health check'
};

export function checkLabel(kind: string): string {
	return CHECKS[kind] ?? kind;
}

const DISKS: Record<string, string> = {
	docker: 'Server disk (Docker)',
	'scratch:video': 'Video worker scratch space',
	'scratch:general': 'General worker scratch space'
};

export function diskLabel(name: string): string {
	return DISKS[name] ?? name;
}

/** "OK, since 2 Dec, 11:30: fine" or "Problem since …: the API does not answer". */
export function checkSentence(c: Check): string {
	const head = c.ok ? 'OK' : 'Problem';
	const detail = c.detail ? `: ${c.detail}` : '';
	return `${head} since ${formatInstant(c.since)}${detail}`;
}

/** What the health check (the "watchdog" service) last did, and how long ago. `now` is for tests. */
export function watchdogSentence(w: Watchdog, now: Date = new Date()): string {
	if (!w.last_seen) return 'The health check has not reported yet.';
	const when = `${ago(new Date(w.last_seen), now)} (${formatInstant(w.last_seen)})`;
	if (w.alive) return `The health check last ran ${when}.`;
	return `The health check last ran ${when}. Nothing is being monitored since.`;
}

const BACKUPS: Record<string, string> = {
	dump: 'Nightly dump',
	base: 'Base backup',
	drill: 'Restore drill'
};

export function backupSentence(b: Backup): string {
	const name = BACKUPS[b.kind] ?? b.kind;
	if (!b.last_at) return `${name}: none recorded yet.`;
	if (b.last_ok === false) {
		const good = b.last_ok_at ? `the last good one was ${formatInstant(b.last_ok_at)}` : 'no good one yet';
		return `${name}: the last run failed (${formatInstant(b.last_at)}); ${good}.`;
	}
	const size = b.last_bytes != null ? `, ${bytesText(b.last_bytes)}` : '';
	return `${name}: good, ${formatInstant(b.last_ok_at ?? b.last_at)}${size}.`;
}

export function archiveSentence(a: Archive | null | undefined): string {
	if (!a) return '';
	if (!a.enabled) return 'Log archiving is switched off on this database.';
	const last = a.last_archived_at ? `, the last at ${formatInstant(a.last_archived_at)}` : '';
	const failed = a.failed_count === 0 ? 'none failed' : `${a.failed_count} failed`;
	return `${a.archived_count} segments archived${last}; ${failed}.`;
}

export function testAlertSentence(left: number): string {
	if (left <= 0) return `You have sent all ${TEST_ALERTS_PER_HOUR} test alerts for this hour. Try again later.`;
	return `You can send ${left} test ${left === 1 ? 'alert' : 'alerts'} this hour.`;
}
