import { describe, expect, it } from 'vitest';
import { CALL_KEY_TEXT, KEYS_LINE, callKey } from './keys';

const key = (code: string, more: Partial<Parameters<typeof callKey>[0]> = {}) => ({ code, altKey: true, ctrlKey: false, metaKey: false, shiftKey: false, ...more });

describe('callKey', () => {
	it('reads Alt+C, Alt+H and Alt+O by the key place', () => {
		expect(callKey(key('KeyC'))).toBe('call');
		expect(callKey(key('KeyH'))).toBe('hangup');
		expect(callKey(key('KeyO'))).toBe('outcome');
	});
	it('never reads a bare letter or another chord', () => {
		expect(callKey(key('KeyC', { altKey: false }))).toBeNull();
		expect(callKey(key('KeyC', { ctrlKey: true }))).toBeNull();
		expect(callKey(key('KeyH', { metaKey: true }))).toBeNull();
		expect(callKey(key('KeyO', { shiftKey: true }))).toBeNull();
		expect(callKey(key('KeyK'))).toBeNull();
	});
	it('ignores a held key', () => {
		expect(callKey(key('KeyC', { repeat: true }))).toBeNull();
	});
	it('shows the same chords it reads', () => {
		for (const t of Object.values(CALL_KEY_TEXT)) expect(KEYS_LINE).toContain(t);
	});
});
