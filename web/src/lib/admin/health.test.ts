import { describe, expect, it } from 'vitest';
import type { JobView } from '$lib/media/types';
import { adminMenuLabel, healthProblems, jobSentence, systemProblemCount, verdict } from './health';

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

	it('the_menu_says_how_many_problems', () => {
		expect(adminMenuLabel(null)).toBe('Admin');
		expect(adminMenuLabel(0)).toBe('Admin');
		expect(adminMenuLabel(1)).toBe('Admin, 1 problem');
		expect(adminMenuLabel(2)).toBe('Admin, 2 problems');
	});
});
