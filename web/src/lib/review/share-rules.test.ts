import { describe, expect, it } from 'vitest';
import {
	answersBy,
	clientDraftingSentence,
	endedWords,
	goingText,
	stillGoing,
	qcRequiredMessage,
	settingsNote,
	needsReason,
	shareDialogLines,
	stillTrue,
	UNDO_MESSAGES,
	WENT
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
	const base = { name: 'Film, Draft 2', company: 'Orrin', checker: 'Meera Nair', passed: true, holdSeconds: 300, dueOn: '2026-12-14', nextNumber: 1 };
	it('says who passed QC, or that nobody did', () => {
		expect(shareDialogLines(base).what).toBe('Film, Draft 2 becomes Version 1 for Orrin. QC passed by Meera.');
		expect(shareDialogLines({ ...base, passed: false }).what).toBe('Film, Draft 2 becomes Version 1 for Orrin. Nobody has passed QC on it.');
	});
	it("says the client's day, from the server", () => {
		expect(shareDialogLines(base).deadline).toBe('Orrin has until Mon 14 Dec, 18:00 IST to answer.');
		expect(shareDialogLines({ ...base, dueOn: '' }).deadline).toBe('');
	});
	it('gives no deadline when nobody at the client can sign in (UI audit 24 Dec, no. 33)', () => {
		expect(shareDialogLines({ ...base, nobodyIn: true }).deadline).toBe('');
	});
	it('says the wait the server holds it for, and that it can be undone', () => {
		expect(shareDialogLines(base).wait).toBe('The message goes out in 5 minutes. Until then you can undo this, and Orrin sees nothing.');
		expect(shareDialogLines({ ...base, holdSeconds: 90 }).wait).toContain('in 2 minutes');
		expect(shareDialogLines({ ...base, holdSeconds: 0 }).wait).toBe('The message goes out right away.');
	});
});

describe('answersBy: after sharing', () => {
	it('when the client answers, and who can still take it back', () => {
		expect(answersBy('Orrin', '2026-12-14')).toBe('Orrin answers by Mon 14 Dec, 18:00 IST. From here only the Lead Artist can take it back.');
		expect(answersBy('Orrin', '')).toBe('From here only the Lead Artist can take it back.');
	});
});

describe('goingText: nothing is called shared before it reached the client', () => {
	const due = '2026-12-10T10:05:00Z';
	const at = (iso: string) => Date.parse(iso);
	it('counts the wait and says you can undo', () => {
		expect(goingText(due, at('2026-12-10T10:00:30Z'), 'Orrin', true)).toBe('Going to Orrin in 5 minutes. You can undo until then.');
		// A clock a moment behind the server's never makes 6 minutes of 5.
		expect(goingText(due, at('2026-12-10T09:59:58Z'), 'Orrin', true)).toContain('in 5 minutes');
		// Somebody else pressed it: no "You can undo".
		expect(goingText(due, at('2026-12-10T10:00:30Z'), 'Orrin', false)).toBe('Going to Orrin in 5 minutes.');
		expect(goingText(due, at('2026-12-10T10:04:50Z'), 'Orrin', true)).toBe('Going to Orrin in less than a minute. You can undo until then.');
		expect(goingText(due, at('2026-12-10T10:06:00Z'), 'Orrin', true)).toBe('Going to Orrin now.');
		expect(goingText(due, at('2026-12-10T10:00:30Z'), 'Orrin', true)).not.toContain('Shared');
	});
});

describe('qcRequiredMessage', () => {
	it('does not send the Lead Artist in a circle', () => {
		expect(qcRequiredMessage(true)).toContain('write a reason');
		expect(qcRequiredMessage(false)).toContain('Ask a colleague');
	});
});

describe('clientDraftingSentence (M-5): the sentence depends on the role', () => {
	it('an artist is sent to the Lead Artist, the Lead Artist is not told to ask the Lead Artist', () => {
		expect(clientDraftingSentence(false)).toContain('Ask the Lead Artist');
		expect(clientDraftingSentence(true)).not.toContain('Ask the Lead Artist');
	});
});

describe('endedWords: what happened when the wait was over', () => {
	const due = '2026-12-10T10:05:00Z';
	const w = { wasWaiting: true, waiting: false, shared: false, due, mine: true };
	it('went to the client', () => {
		expect(endedWords({ ...w, shared: true, now: Date.parse('2026-12-10T10:05:30Z') })).toBe('It went to the client.');
	});
	it('did not go out only when its time had come', () => {
		expect(endedWords({ ...w, now: Date.parse('2026-12-10T10:06:00Z') })).toContain('did not go out');
	});
	it('"in your notifications" only to the person who pressed', () => {
		const late = { ...w, now: Date.parse('2026-12-10T10:06:00Z') };
		expect(endedWords(late)).toContain('in your notifications');
		expect(endedWords({ ...late, mine: false })).toBe('The share did not go out, and the client saw nothing.');
	});
	it('undone before its time says so, never "did not go out"', () => {
		const said = endedWords({ ...w, now: Date.parse('2026-12-10T10:01:00Z') });
		expect(said).toBe('It was undone. The client saw nothing.');
		expect(said).not.toContain('did not go out');
	});
	it('"It went to the client." does not stay once the client has it no more', () => {
		expect(stillTrue(WENT, true)).toBe(WENT);
		expect(stillTrue(WENT, false)).toBe('');
		expect(stillTrue('It was undone. The client saw nothing.', false)).toBe('It was undone. The client saw nothing.');
	});
	it('nothing while it still waits or never did', () => {
		expect(endedWords({ ...w, waiting: true, now: 0 })).toBe('');
		expect(endedWords({ ...w, wasWaiting: false, now: 0 })).toBe('');
	});
});

describe('settingsNote: what a change does from now on', () => {
	const was = { who: 'artist' as const, req: false };
	it('says what changes now', () => {
		expect(settingsNote(was, { who: 'lead', req: false })).toBe('Artists can no longer share on this project. New versions wait for the Lead Artist.');
		expect(settingsNote({ who: 'lead', req: false }, was)).toBe('Artists can share their own versions again.');
		expect(settingsNote(was, { who: 'artist', req: true })).toBe(
			'Drafts need QC before they can be shared. Shares that are waiting are checked again at the end.'
		);
		expect(settingsNote({ who: 'artist', req: true }, was)).toBe('Sharing no longer waits for QC.');
		expect(settingsNote(was, was)).toBe('');
	});
});

describe('UNDO_MESSAGES', () => {
	it('already_shared says only the Lead Artist can take it back', () => {
		expect(UNDO_MESSAGES.already_shared).toContain('Lead Artist');
	});
});

describe('stillGoing: a share with no wait has reached the client', () => {
	const due = '2026-12-10T10:05:00.400Z';
	const at = (iso: string) => Date.parse(iso);
	it("treats a due time within the clock's own error as now", () => {
		// The server's clock is read from a header that only counts whole seconds.
		expect(stillGoing(due, at('2026-12-10T10:04:59.100Z'))).toBe(false);
		expect(stillGoing(due, at('2026-12-10T10:05:01Z'))).toBe(false);
		expect(stillGoing(due, at('2026-12-10T10:04:50Z'))).toBe(true);
		expect(stillGoing(due, at('2026-12-10T10:00:00Z'))).toBe(true);
		expect(stillGoing('', at('2026-12-10T10:00:00Z'))).toBe(false);
	});
});
