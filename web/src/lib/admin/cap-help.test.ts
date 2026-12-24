import { describe, expect, test } from 'vitest';
import { CAP_HELP, capHelp } from './cap-help';

describe('capHelp', () => {
	test('a known right has a one-line sentence', () => {
		expect(capHelp('version.share')).toBe('Show a version to the client: only on projects they started or are the contact for, unless the role sees all.');
	});
	test('an unknown right has no line, never an invented one', () => {
		expect(capHelp('nope.nothing')).toBe('');
	});
	test('every line is short, ends with a full stop and has no raw key in it', () => {
		for (const [key, line] of Object.entries(CAP_HELP)) {
			expect(line.length, key).toBeLessThan(110);
			expect(line.endsWith('.'), key).toBe(true);
			expect(line, key).not.toMatch(/[a-z]+\.[a-z_]+/);
		}
	});
});
