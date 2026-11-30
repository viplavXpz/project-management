/** The UI kit showcase page exists only with PUBLIC_TEST_HARNESS=1. */
import { afterEach, describe, expect, it } from 'vitest';
import { load } from '../../routes/(app)/dev/ui-kit/+page.server';

type Load = (event: unknown) => unknown;
const run = () => (load as unknown as Load)({});

describe('ui-kit showcase gate', () => {
	const before = process.env.PUBLIC_TEST_HARNESS;
	afterEach(() => {
		if (before === undefined) delete process.env.PUBLIC_TEST_HARNESS;
		else process.env.PUBLIC_TEST_HARNESS = before;
	});

	it('is a 404 without the flag', () => {
		delete process.env.PUBLIC_TEST_HARNESS;
		expect(run).toThrow(expect.objectContaining({ status: 404 }));
		process.env.PUBLIC_TEST_HARNESS = 'true';
		expect(run).toThrow(expect.objectContaining({ status: 404 }));
	});

	it('loads with PUBLIC_TEST_HARNESS=1', () => {
		process.env.PUBLIC_TEST_HARNESS = '1';
		expect(run()).toEqual({});
	});
});
