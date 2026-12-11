import { describe, expect, it } from 'vitest';
import { callText, callTone, lastNote, nextStep } from './lead';

describe('the Call button of the lead page', () => {
	it('names the number it dials', () => {
		expect(callText({ label: 'Call' }, '+919876543210')).toBe('Call +919876543210');
	});
	it('says Call from my phone where browser calling is not available', () => {
		expect(callText({ label: 'Call from my phone' }, '+919876543210')).toBe('Call from my phone');
	});
	it('is just Call when the person has no number', () => {
		expect(callText(null, undefined)).toBe('Call');
	});
	it('is the main (orange) button until the outcome form is open, then it steps back', () => {
		expect(callTone(false)).toBe('main');
		expect(callTone(true)).toBe('quiet');
	});
});

describe('the next step', () => {
	it('is the status name with its follow-up day and time', () => {
		expect(nextStep({ statusName: 'Call back', follow_up_on: '2026-12-14', follow_up_time: '10:30:00', meeting_at: null })).toBe('Call back, Mon 14 Dec 10:30');
	});
	it('is the status name alone with no follow-up', () => {
		expect(nextStep({ statusName: 'Interested', follow_up_on: null, follow_up_time: null, meeting_at: null })).toBe('Interested');
	});
	it('leaves the meeting to its own line (with Move and Cancel)', () => {
		expect(nextStep({ statusName: 'Meeting set', follow_up_on: null, follow_up_time: null, meeting_at: '2026-12-15T09:30:00Z' })).toBe('Meeting set');
	});
	it('is empty until the status name is known (never the raw code)', () => {
		expect(nextStep({ statusName: '', follow_up_on: '2026-12-14', follow_up_time: null, meeting_at: null })).toBe('');
	});
});

describe('the last note', () => {
	it('reads the server\'s text, or a bare string', () => {
		expect(lastNote({ text: 'Asked for the deck', by: 'Asha' })).toBe('Asked for the deck');
		expect(lastNote('Sent the deck')).toBe('Sent the deck');
	});
	it('is empty when there is none', () => {
		expect(lastNote(null)).toBe('');
		expect(lastNote(undefined)).toBe('');
	});
	it('is one line', () => {
		expect(lastNote({ text: 'a\nb' })).toBe('a b');
	});
});

describe('review focus 5: Back on the lead page from a new tab or a notification', () => {
	it('the page names People as its parent, so a direct open goes to /sales/people', async () => {
		const { readFileSync } = await import('node:fs');
		const { fileURLToPath } = await import('node:url');
		const { backLink } = await import('$lib/ui/back');
		const page = readFileSync(fileURLToPath(new URL('../../../routes/(app)/sales/people/[id]/+page.svelte', import.meta.url)), 'utf8');
		// People, outside the calling layout; opened from Today (?queue=today), Today (Task F3).
		expect(page).toContain("parent={queued ? { label: 'Today', href: '/sales/today' } : { label: 'People', href: '/sales/people' }}");
		const origin = 'https://portal.example';
		const parent = { label: 'People', href: '/sales/people' };
		const here = `${origin}/sales/people/p1`;
		// A new tab or an email link: nothing before it.
		expect(backLink({ parent, previous: null, current: here, origin })).toEqual({ href: '/sales/people', label: 'Back to People', viaHistory: false });
		// A notification link (/n/<id>) or an outside page is not a place to go back to.
		expect(backLink({ parent, previous: `${origin}/n/abc`, current: here, origin }).href).toBe('/sales/people');
		expect(backLink({ parent, previous: 'https://elsewhere.example/x', current: here, origin }).href).toBe('/sales/people');
	});
});
