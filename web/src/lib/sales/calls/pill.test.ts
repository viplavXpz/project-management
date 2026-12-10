import { describe, expect, it } from 'vitest';
import { pillLabel } from './pill';

describe('the phone pill in the top bar', () => {
	it('says Ready when the phone is registered and idle', () => {
		expect(pillLabel('ready', false)).toBe('Ready');
	});
	it('says On call during a call, whatever the dock says', () => {
		expect(pillLabel('ready', true)).toBe('On call');
		expect(pillLabel('other_tab', true)).toBe('On call');
	});
	it('says Offline while the phone has not registered', () => {
		expect(pillLabel('offline', false)).toBe('Offline');
	});
	it('says another tab is the phone', () => {
		expect(pillLabel('other_tab', false)).toBe('Phone in another tab');
	});
	it('is lit only when ready or on a call', () => {
		expect(pillLabel('off', false)).toBe('');
	});
});
