import { describe, expect, test } from 'vitest';
import { CAP_HELP, LEAD_CAPS, LEAD_NOTE, capHelp } from './cap-help';

describe('capHelp', () => {
	test('a known right has a one-line sentence', () => {
		expect(capHelp('version.share')).toBe('Show a version to the client.');
	});
	test('the Lead\u2019s powers say what reaches the client, and where they work is said once', () => {
		// Round 7 (5.6): the client reads the studio note on their project page.
		expect(capHelp('studio_note.post')).toBe('Write the short note the client reads on their project page.');
		expect(capHelp('date_change.request')).toContain('Move the dates the client agreed');
		for (const key of LEAD_CAPS) expect(capHelp(key), key).not.toBe('');
		expect(LEAD_NOTE).toBe('Lead powers work only on projects the person created or is the contact for, unless the role sees all projects.');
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
