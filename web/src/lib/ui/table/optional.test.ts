import { describe, expect, it } from 'vitest';
import { getOptional } from './optional';

const fake = (status: number, body: unknown = {}) => (async () => new Response(status === 204 ? null : JSON.stringify(body), { status })) as unknown as typeof fetch;

describe('getOptional', () => {
	it('answers null for a 404 (an older API) and the body for a 200', async () => {
		expect(await getOptional(fake(404), '/api/sales/views')).toBeNull();
		expect(await getOptional(fake(200, { views: [] }), '/api/sales/views')).toEqual({ views: [] });
	});
	it('throws the server sentence for any other failure', async () => {
		await expect(getOptional(fake(422, { message: 'Bad table.' }), '/x')).rejects.toThrow('Bad table.');
	});
});
