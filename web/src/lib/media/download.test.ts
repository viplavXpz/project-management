import { describe, expect, it, vi } from 'vitest';
import { saveFromUrl } from './download';

function fakeFetch(status: number | 'throw'): typeof fetch {
	return (async () => {
		if (status === 'throw') throw new TypeError('Failed to fetch');
		return new Response(status >= 400 ? '<Error/>' : 'x', { status });
	}) as unknown as typeof fetch;
}

describe('saveFromUrl (CLIENT-10)', () => {
	it('starts the download for a link that answers', async () => {
		const open = vi.fn();
		expect(await saveFromUrl('https://s/x', { fetch: fakeFetch(206), open })).toBe('started');
		expect(open).toHaveBeenCalledWith('https://s/x');
	});

	it('does not touch the page for an expired or missing object', async () => {
		for (const status of [403, 404, 400]) {
			const open = vi.fn();
			expect(await saveFromUrl('https://s/x', { fetch: fakeFetch(status), open })).toBe('unavailable');
			expect(open).not.toHaveBeenCalled();
		}
	});

	it('still tries when the store cannot be probed from the page', async () => {
		const open = vi.fn();
		expect(await saveFromUrl('https://s/x', { fetch: fakeFetch('throw'), open })).toBe('started');
		expect(open).toHaveBeenCalled();
	});
});
