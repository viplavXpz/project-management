import { describe, expect, it } from 'vitest';
import { colleagueStatus } from './colleague-status';

describe('colleagueStatus', () => {
	const labels = new Map([['CB', 'Call back']]);
	it('prefers_the_name_the_server_sent', () => {
		expect(colleagueStatus({ status: 'CB', status_label: 'Call again' }, labels)).toBe('Call again');
	});
	it('falls_back_to_the_studio_list', () => {
		expect(colleagueStatus({ status: 'CB' }, labels)).toBe('Call back');
	});
	it('never_returns_the_key', () => {
		expect(colleagueStatus({ status: 'UNKNOWN' }, labels)).toBe('');
		expect(colleagueStatus({ status: 'CB', status_label: ' ' }, new Map())).toBe('');
	});
});
