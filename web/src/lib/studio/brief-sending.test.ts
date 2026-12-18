import { expect, it } from 'vitest';
import { sendingLine } from './brief-sending';

it('says nothing when nothing is on its way', () => {
	expect(sendingLine([])).toBe('');
	expect(sendingLine(['ready', 'ready'])).toBe('');
	expect(sendingLine(['failed', 'paused'])).toBe('');
});
it('counts what has arrived', () => {
	expect(sendingLine(['ready', 'uploading', 'queued'])).toBe('Sending the brief: 1 of 3 files. Keep this page open.');
	expect(sendingLine(['uploading'])).toBe('Sending the brief: 0 of 1 file. Keep this page open.');
});
