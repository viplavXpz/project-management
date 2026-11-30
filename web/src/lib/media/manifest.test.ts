import { describe, expect, it } from 'vitest';
import { ManifestError, loadManifest, manifestPath, refreshDelay } from './manifest';
import type { MediaManifestClient } from './types';

const T0 = Date.parse('2026-12-01T09:00:00Z');

function manifest(expiresAt: string, url = 'u1'): MediaManifestClient {
	return {
		file_id: 'f',
		media_kind: 'video',
		sources: [{ rendition: 'video_720', url, content_type: 'video/mp4', bytes: 1 }],
		expires_at: expiresAt,
		watermark: { enabled: true, lines: ['Riya'] }
	} as MediaManifestClient;
}

/** A fake clock and timer queue. */
function clock() {
	let now = T0;
	const timers: { at: number; fn: () => void; id: number }[] = [];
	let next = 1;
	return {
		now: () => now,
		setTimer: (fn: () => void, ms: number) => {
			const id = next++;
			timers.push({ at: now + ms, fn, id });
			return id;
		},
		clearTimer: (id: unknown) => {
			const i = timers.findIndex((t) => t.id === id);
			if (i >= 0) timers.splice(i, 1);
		},
		pending: () => timers.map((t) => t.at - now),
		async advance(ms: number) {
			now += ms;
			for (const t of timers.filter((t) => t.at <= now)) {
				timers.splice(timers.indexOf(t), 1);
				t.fn();
			}
			await new Promise((r) => setTimeout(r, 0));
		}
	};
}

function fakeFetch(responses: (() => Response)[]) {
	const calls: string[] = [];
	const fn = (async (input: RequestInfo | URL) => {
		calls.push(String(input));
		const next = responses.shift();
		if (!next) throw new Error('unexpected fetch');
		return next();
	}) as typeof fetch;
	return { fn, calls };
}

const json = (body: unknown, status = 200) => () =>
	new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

describe('refreshDelay', () => {
	it('is 5 minutes before expiry for the normal 1 h URLs', () => {
		expect(refreshDelay(new Date(T0 + 3600_000).toISOString(), T0)).toBe(55 * 60_000);
	});
	it('is half the lifetime for short lifetimes, and never under a second', () => {
		expect(refreshDelay(new Date(T0 + 10_000).toISOString(), T0)).toBe(5_000);
		expect(refreshDelay(new Date(T0 - 60_000).toISOString(), T0)).toBe(1_000);
	});
});

describe('loadManifest', () => {
	it('fetches the file’s manifest path and schedules the refresh', async () => {
		const c = clock();
		const f = fakeFetch([json(manifest(new Date(T0 + 3600_000).toISOString()))]);
		const h = await loadManifest(f.fn, 'p 1', 'f1', c);
		expect(f.calls).toEqual([manifestPath('p 1', 'f1')]);
		expect(f.calls[0]).toBe('/api/projects/p%201/files/f1/media');
		expect(c.pending()).toEqual([55 * 60_000]);
		h.dispose();
		expect(c.pending()).toEqual([]);
	});

	it('refreshes before expiry and reports the new manifest', async () => {
		const c = clock();
		const changes: string[] = [];
		const f = fakeFetch([
			json(manifest(new Date(T0 + 10_000).toISOString(), 'u1')),
			json(manifest(new Date(T0 + 20_000).toISOString(), 'u2'))
		]);
		const h = await loadManifest(f.fn, 'p', 'f', {
			...c,
			onChange: (m) => changes.push(m.sources[0].url)
		});
		await c.advance(5_000);
		expect(changes).toEqual(['u2']);
		expect(h.current.sources[0].url).toBe('u2');
		// The next refresh is scheduled from the new expiry.
		expect(c.pending()).toEqual([7_500]);
		h.dispose();
	});

	it('refreshes once on a burst of media errors', async () => {
		const c = clock();
		const f = fakeFetch([
			json(manifest(new Date(T0 + 3600_000).toISOString(), 'u1')),
			json(manifest(new Date(T0 + 3600_000).toISOString(), 'u2'))
		]);
		const h = await loadManifest(f.fn, 'p', 'f', c);
		const el = new EventTarget();
		const detach = h.watch(el);
		el.dispatchEvent(new Event('error'));
		el.dispatchEvent(new Event('error'));
		await new Promise((r) => setTimeout(r, 0));
		expect(f.calls.length).toBe(2);
		expect(h.current.sources[0].url).toBe('u2');
		detach();
		h.dispose();
	});

	it('rejects with the API error code, and stops refreshing on 404', async () => {
		const f = fakeFetch([json({ error: 'not_found' }, 404)]);
		await expect(loadManifest(f.fn, 'p', 'f', clock())).rejects.toEqual(
			new ManifestError(404, 'not_found')
		);

		const c = clock();
		const errors: unknown[] = [];
		const g = fakeFetch([
			json(manifest(new Date(T0 + 10_000).toISOString())),
			json({ error: 'not_found' }, 404)
		]);
		const h = await loadManifest(g.fn, 'p', 'f', { ...c, onError: (e) => errors.push(e) });
		await c.advance(5_000);
		expect(errors).toHaveLength(1);
		expect(c.pending()).toEqual([]);
		h.dispose();
	});
});
