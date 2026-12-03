import { describe, expect, it } from 'vitest';
import {
	clientDraftingSentence,
	countdownText,
	endedWords,
	needsReason,
	shareDialogLines,
	UNDO_MESSAGES
} from './share-rules';

describe('needsReason: a reason is asked only to go on without QC the project wants', () => {
	it('holders of version.share, QC required, nobody passed', () => {
		expect(needsReason({ required: true, passed: false, holdsShare: true })).toBe(true);
		expect(needsReason({ required: true, passed: true, holdsShare: true })).toBe(false);
		expect(needsReason({ required: false, passed: false, holdsShare: true })).toBe(false);
		expect(needsReason({ required: true, passed: false, holdsShare: false })).toBe(false);
	});
});

describe('shareDialogLines', () => {
	const base = { name: 'Film, Draft 2', company: 'Orrin', checker: 'Meera Nair', passed: true };
	it('says who passed QC, or that nobody did', () => {
		expect(shareDialogLines(base).what).toBe('Film, Draft 2 becomes a version for Orrin. QC passed by Meera.');
		expect(shareDialogLines({ ...base, passed: false }).what).toBe('Film, Draft 2 becomes a version for Orrin. Nobody has passed QC on it.');
	});
	it('says the wait and that it can be undone', () => {
		expect(shareDialogLines(base).wait).toBe('The message goes out in 5 minutes. Until then you can undo this, and Orrin sees nothing.');
	});
});

describe('countdownText', () => {
	const due = '2026-12-10T10:05:00Z';
	const at = (iso: string) => Date.parse(iso);
	it('counts minutes, then says less than a minute, then nothing', () => {
		expect(countdownText(due, at('2026-12-10T10:00:30Z'))).toBe('The message to the client goes out in 5 minutes.');
		expect(countdownText(due, at('2026-12-10T10:03:50Z'))).toBe('The message to the client goes out in 2 minutes.');
		expect(countdownText(due, at('2026-12-10T10:04:50Z'))).toBe('The message to the client goes out in less than a minute.');
		expect(countdownText(due, at('2026-12-10T10:06:00Z'))).toBe('The message to the client is going out now.');
	});
});

describe('clientDraftingSentence (M-5): the sentence depends on the role', () => {
	it('an artist is sent to the Lead, the Lead is not told to ask the Lead', () => {
		expect(clientDraftingSentence(false)).toContain('Ask the Lead');
		expect(clientDraftingSentence(true)).not.toContain('Ask the Lead');
	});
});

describe('endedWords: what happened when the wait was over', () => {
	it('shared, not shared, or still waiting', () => {
		expect(endedWords({ wasWaiting: true, waiting: false, shared: true })).toBe('It went to the client.');
		expect(endedWords({ wasWaiting: true, waiting: false, shared: false })).toContain('did not go out');
		expect(endedWords({ wasWaiting: true, waiting: true, shared: false })).toBe('');
		expect(endedWords({ wasWaiting: false, waiting: false, shared: false })).toBe('');
	});
});

describe('UNDO_MESSAGES', () => {
	it('already_shared says only the Lead can take it back', () => {
		expect(UNDO_MESSAGES.already_shared).toContain('Lead');
	});
});
