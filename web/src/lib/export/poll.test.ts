import { describe, expect, it } from 'vitest';
import { POLL_CAP_MS, POLL_INTERVAL_MS, pollExport, type ExportStatusView } from './poll';

/** A fake clock: `sleep` moves time on at once and records each wait. */
function fakeTime() {
	let now = 0;
	const waits: number[] = [];
	return {
		now: () => now,
		waits,
		sleep: async (ms: number, signal?: AbortSignal) => {
			if (signal?.aborted) throw new DOMException('aborted', 'AbortError');
			waits.push(ms);
			now += ms;
		}
	};
}

function status(s: ExportStatusView['status'], url?: string): ExportStatusView {
	return { export_id: 'e1', status: s, rows: 3, fingerprint: 'ab', expires_at: '2026-12-02T09:00:00Z', ...(url ? { url } : {}) };
}

describe('pollExport', () => {
	it('asks every 2 s until the PDF is ready, then hands over the link', async () => {
		const t = fakeTime();
		const answers = [status('queued'), status('queued'), status('ready', 'https://example.com/x.pdf')];
		let asked = 0;
		const got = await pollExport(async () => answers[asked++], { now: t.now, sleep: t.sleep });
		expect(got).toEqual({ kind: 'ready', status: answers[2] });
		expect(asked).toBe(3);
		expect(t.waits).toEqual([POLL_INTERVAL_MS, POLL_INTERVAL_MS]);
		expect(POLL_INTERVAL_MS).toBe(2000);
	});

	it('stops at once on a failed or expired export', async () => {
		for (const s of ['failed', 'expired'] as const) {
			const t = fakeTime();
			const got = await pollExport(async () => status(s), { now: t.now, sleep: t.sleep });
			expect(got).toEqual({ kind: 'failed' });
			expect(t.waits).toEqual([]);
		}
	});

	it('gives up after 2 minutes', async () => {
		const t = fakeTime();
		let asked = 0;
		const got = await pollExport(
			async () => {
				asked++;
				return status('queued');
			},
			{ now: t.now, sleep: t.sleep }
		);
		expect(got).toEqual({ kind: 'timeout' });
		expect(POLL_CAP_MS).toBe(120_000);
		expect(t.now()).toBeLessThanOrEqual(POLL_CAP_MS);
		expect(asked).toBe(POLL_CAP_MS / POLL_INTERVAL_MS + 1);
	});

	it('keeps asking through a failed request (a network blip is not a failed export)', async () => {
		const t = fakeTime();
		const answers: (ExportStatusView | null)[] = [null, status('ready', 'u')];
		let asked = 0;
		const got = await pollExport(async () => answers[asked++], { now: t.now, sleep: t.sleep });
		expect(got.kind).toBe('ready');
	});

	it('a ready status without a link is not ready yet', async () => {
		const t = fakeTime();
		const answers = [status('ready'), status('ready', 'u')];
		let asked = 0;
		const got = await pollExport(async () => answers[asked++], { now: t.now, sleep: t.sleep });
		expect(got).toEqual({ kind: 'ready', status: answers[1] });
	});

	it('stops when the page is left (aborted)', async () => {
		const t = fakeTime();
		const leave = new AbortController();
		let asked = 0;
		const got = await pollExport(
			async () => {
				asked++;
				if (asked === 2) leave.abort();
				return status('queued');
			},
			{ now: t.now, sleep: t.sleep, signal: leave.signal }
		);
		expect(got).toEqual({ kind: 'aborted' });
		expect(asked).toBe(2);
		const before = new AbortController();
		before.abort();
		expect(await pollExport(async () => status('ready', 'u'), { signal: before.signal })).toEqual({ kind: 'aborted' });
	});
});
