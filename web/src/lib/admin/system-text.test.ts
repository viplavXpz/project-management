import { describe, expect, it } from 'vitest';
import {
	archiveSentence,
	backupSentence,
	bytesText,
	checkLabel,
	checkSentence,
	diskLabel,
	testAlertSentence,
	watchdogSentence
} from './system-text';

const GIB = 1024 ** 3;

describe('System page sentences', () => {
	it('shows sizes in the unit a person reads', () => {
		expect(bytesText(0)).toBe('0 B');
		expect(bytesText(1536)).toBe('1.5 KiB');
		expect(bytesText(5 * 1024 ** 2)).toBe('5.0 MiB');
		expect(bytesText(40 * GIB)).toBe('40.0 GiB');
		expect(bytesText(2.5 * 1024 ** 4)).toBe('2.5 TiB');
	});

	it('names every check and disk, and falls back to the key', () => {
		expect(checkLabel('site')).toBe('Site (API and web)');
		expect(checkLabel('notifier')).toBe('Alert delivery');
		expect(checkLabel('watchdog')).toBe('Health check');
		expect(checkLabel('something_new')).toBe('something_new');
		expect(diskLabel('docker')).toBe('Server disk (Docker)');
		expect(diskLabel('scratch:video')).toBe('Video worker scratch space');
		expect(diskLabel('scratch:general')).toBe('General worker scratch space');
		expect(diskLabel('other')).toBe('other');
	});

	it('says whether a check is fine and since when', () => {
		const ok = { kind: 'site', ok: true, since: '2026-12-02T06:00:00Z', checked_at: '2026-12-02T06:05:00Z', detail: 'fine' };
		expect(checkSentence(ok)).toMatch(/^OK/);
		const bad = { ...ok, ok: false, detail: 'the API does not answer' };
		const text = checkSentence(bad);
		expect(text).toMatch(/^Problem since /);
		expect(text).toContain('the API does not answer');
	});

	it('says how fresh the health check is, and how long ago (L8: no "watchdog" on the page)', () => {
		const now = new Date('2026-12-03T06:00:00Z');
		expect(watchdogSentence({ alive: true, last_seen: '2026-12-03T05:59:00Z' }, now)).toMatch(/^The health check last ran just now/);
		const late = watchdogSentence({ alive: false, last_seen: '2026-12-02T06:00:00Z' }, now);
		expect(late).toMatch(/^The health check last ran 1 day ago \(/);
		expect(late).toContain('Nothing is being monitored since.');
		expect(watchdogSentence({ alive: false, last_seen: null })).toBe('The health check has not reported yet.');
		expect(late.toLowerCase()).not.toContain('watchdog');
	});

	it('describes backups', () => {
		expect(backupSentence({ kind: 'dump', last_at: null, last_ok: null, last_ok_at: null, last_bytes: null })).toBe(
			'Nightly dump: none recorded yet.'
		);
		const good = backupSentence({
			kind: 'base',
			last_at: '2026-12-02T01:00:00Z',
			last_ok: true,
			last_ok_at: '2026-12-02T01:00:00Z',
			last_bytes: 5 * 1024 ** 2
		});
		expect(good).toMatch(/^Base backup: good, /);
		expect(good).toContain('5.0 MiB');
		const failed = backupSentence({
			kind: 'dump',
			last_at: '2026-12-02T01:00:00Z',
			last_ok: false,
			last_ok_at: null,
			last_bytes: null
		});
		expect(failed).toMatch(/^Nightly dump: the last run failed/);
		expect(failed).toContain('no good one yet');
		expect(backupSentence({ kind: 'drill', last_at: null, last_ok: null, last_ok_at: null, last_bytes: null })).toBe(
			'Restore drill: none recorded yet.'
		);
	});

	it('describes the log archive', () => {
		expect(archiveSentence(null)).toBe('');
		expect(
			archiveSentence({ enabled: false, archived_count: 0, failed_count: 0, last_archived_at: null, last_failed_at: null })
		).toBe('Log archiving is switched off on this database.');
		const on = archiveSentence({
			enabled: true,
			archived_count: 120,
			failed_count: 0,
			last_archived_at: '2026-12-02T06:00:00Z',
			last_failed_at: null
		});
		expect(on).toContain('120 segments archived');
		expect(on).toContain('none failed');
	});

	it('counts the test alerts left', () => {
		expect(testAlertSentence(3)).toBe('You can send 3 test alerts this hour.');
		expect(testAlertSentence(1)).toBe('You can send 1 test alert this hour.');
		expect(testAlertSentence(0)).toBe('You have sent all 3 test alerts for this hour. Try again later.');
	});
});
