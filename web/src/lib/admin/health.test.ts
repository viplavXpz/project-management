import { describe, expect, it } from 'vitest';
import type { JobView } from '$lib/media/types';
import { bySeriousness, faults, healthProblems, jobSentence, systemProblemCount, verdict } from './health';

const system = (over: Record<string, unknown> = {}) =>
	({
		watchdog: { alive: true, last_seen: '2026-12-02T09:00:00Z' },
		checks: [{ kind: 'site', ok: true, detail: 'fine', since: '2026-12-01T09:00:00Z', checked_at: '2026-12-02T09:00:00Z' }],
		backups: [],
		disks: [],
		archive: null,
		recent_alerts: [],
		test_alerts_left: 3,
		...over
	}) as never;
const job = (over: Partial<JobView> = {}) =>
	({ id: 'j1', kind: 'process_image', status: 'dead', file_fault: false, last_error: null, payload: {}, ...over }) as JobView;
const notify = (over: Record<string, unknown> = {}) =>
	({
		email: { paused: null },
		failed_7d: [],
		people: [],
		queue: { held: 0, queued: 0 },
		recent_alerts: [],
		whatsapp: {},
		...over
	}) as never;

describe('health', () => {
	it('nothing_wrong_is_all_fine', () => {
		expect(healthProblems({ system: system(), jobs: [], notify: notify() })).toEqual([]);
		expect(verdict(0)).toBe('All fine');
		expect(verdict(1)).toBe('1 thing needs you');
		expect(verdict(2)).toBe('2 things need you');
	});

	it('backups_never_made_and_archiving_off_are_said_calmly_in_production', () => {
		const never = (kind: string) => ({ kind, last_at: null, last_ok: null, last_ok_at: null, last_bytes: null });
		const made = { ...never('dump'), last_at: '2026-12-02T01:00:00Z', last_ok: true, last_ok_at: '2026-12-02T01:00:00Z' };
		const off = { enabled: false, archived_count: 0, failed_count: 0, last_archived_at: null, last_failed_at: null };
		const bare = { backups: [never('dump'), never('base'), never('drill')], archive: off };
		// A test or development stack has neither and is fine.
		expect(healthProblems({ system: system({ ...bare, backups_expected: false }), jobs: [], notify: null })).toEqual([]);
		const s = system({ ...bare, backups_expected: true });
		const ps = healthProblems({ system: s, jobs: [], notify: null });
		expect(ps.map((p) => p.title)).toEqual(['No backup was made yet', 'Point-in-time recovery is off']);
		expect(ps[0].sentence).toContain('nightly dump or base backup');
		expect(verdict(ps.length, ps.length - faults(ps))).toBe('Working, 2 things to set up');
		expect(verdict(3, 2)).toBe('3 things need you');
		expect(systemProblemCount(s)).toBe(0);
		// One of the two is there: exactly the other is named.
		const half = healthProblems({ system: system({ backups: [made, never('base')], archive: { ...off, enabled: true }, backups_expected: true }), jobs: [], notify: null });
		expect(half.map((p) => p.title)).toEqual(['No base backup was made yet']);
		// The watchdog already says it.
		const said = system({ ...bare, backups_expected: true, checks: [{ kind: 'backups', ok: false, detail: 'none', since: '2026-12-02T08:00:00Z', checked_at: '2026-12-02T09:00:00Z' }] });
		expect(healthProblems({ system: said, jobs: [], notify: null }).map((p) => p.id)).toEqual(['check-backups', 'archive-off']);
	});

	it('a_failing_check_is_one_row_with_its_own_words', () => {
		const s = system({ checks: [{ kind: 'site', ok: false, detail: 'the API does not answer', since: '2026-12-02T08:55:00Z', checked_at: '2026-12-02T09:00:00Z' }] });
		const [p] = healthProblems({ system: s, jobs: [], notify: null });
		expect(p.title).toBe('Site (API and web) has a problem');
		expect(p.sentence).toContain('the API does not answer');
	});

	it('a_silent_watchdog_is_called_out_and_counted', () => {
		const s = system({ watchdog: { alive: false, last_seen: null } });
		expect(healthProblems({ system: s, jobs: [], notify: null })[0].title).toBe('Nobody is watching the system');
		expect(systemProblemCount(s)).toBe(1);
	});

	it('paused_email_offers_resume_and_failed_messages_are_counted', () => {
		const n = notify({
			email: { paused: { since: '2026-12-02T08:00:00Z', reason: '10 of 200 emails bounced in 30 days (5.0%)' } },
			failed_7d: [{ event: 'review_ready', channel: 'whatsapp', count: 3 }]
		});
		const ps = healthProblems({ system: null, jobs: [], notify: n });
		expect(ps.map((p) => p.id)).toEqual(['email-paused', 'failed-messages']);
		expect(ps[0].action).toEqual({ kind: 'resume' });
		expect(ps[0].sentence).toContain('10 of 200 emails bounced');
		expect(ps[0].sentence).toContain('Sign-in codes are not affected');
		expect(ps[1].title).toBe('3 messages did not go out');
	});

	it('a_stopped_job_offers_try_again_unless_the_file_itself_is_at_fault', () => {
		const ps = healthProblems({ system: null, jobs: [job(), job({ id: 'j2', file_fault: true, status: 'failed' })], notify: null });
		expect(ps[0].action).toEqual({ kind: 'replay', job: expect.objectContaining({ id: 'j1' }) });
		expect(ps[1].action).toBeUndefined();
		expect(jobSentence(job({ file_fault: true }))).toContain('trying again would fail');
	});

	it('the_jobs_check_is_not_said_twice_when_the_jobs_are_listed', () => {
		const s = system({ checks: [{ kind: 'jobs', ok: false, detail: '2 dead', since: '2026-12-02T08:00:00Z', checked_at: '2026-12-02T09:00:00Z' }] });
		expect(healthProblems({ system: s, jobs: [job()], notify: null })).toHaveLength(1);
		expect(healthProblems({ system: s, jobs: [], notify: null })).toHaveLength(1);
	});

	it('every_problem_says_what_stops_how_serious_and_who_fixes_it_and_never_shows_a_setting_name', () => {
		const s = system({ watchdog: { alive: false, last_seen: '2026-12-01T09:00:00Z' }, checks: [{ kind: 'disk', ok: false, detail: 'full', since: '2026-12-02T08:00:00Z', checked_at: '2026-12-02T09:00:00Z' }] });
		const n = notify({ email: { paused: { since: '2026-12-02T08:00:00Z', reason: null } } });
		const ps = healthProblems({ system: s, jobs: [job()], notify: n });
		for (const p of ps) {
			expect(['now', 'soon', 'fyi']).toContain(p.level);
			expect(p.effect.length, p.id).toBeGreaterThan(20);
			expect(p.who.length, p.id).toBeGreaterThan(2);
			expect(`${p.title} ${p.sentence} ${p.effect} ${p.who}`, p.id).not.toMatch(/[A-Z]+_[A-Z_]+|watchdog/i);
		}
		const watchdog = ps.find((p) => p.id === 'watchdog')!;
		expect(watchdog.level).toBe('soon');
		expect(watchdog.who).toBe('Whoever runs your server');
		// The copy is for the person who runs the server: it may name the service.
		expect(watchdog.copy).toContain('watchdog');
		expect(ps.find((p) => p.id === 'check-disk')!.level).toBe('now');
		// Something you can do yourself has no message to hand on.
		expect(ps.find((p) => p.id === 'email-paused')!.copy).toBeUndefined();
	});

	it('problems_are_grouped_most_serious_first', () => {
		const s = system({ watchdog: { alive: false, last_seen: null }, checks: [{ kind: 'disk', ok: false, detail: 'full', since: '2026-12-02T08:00:00Z', checked_at: '2026-12-02T09:00:00Z' }] });
		const groups = bySeriousness(healthProblems({ system: s, jobs: [], notify: null }));
		expect(groups.map((g) => g.level)).toEqual(['now', 'soon']);
		expect(groups[0].problems.map((p) => p.id)).toEqual(['check-disk']);
		expect(bySeriousness([])).toEqual([]);
	});
});
