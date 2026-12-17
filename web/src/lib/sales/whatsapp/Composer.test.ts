import { describe, expect, it } from 'vitest';
import { blockText, canSubmit, composerMode, keyAction, refusalText, sendQueue, templateButton } from './composer';
import { minutesText, newestSeen, oldestFirst, ticks, windowLine } from './window';

describe('the message box', () => {
	it('text_box_hidden_and_template_picker_shown_when_the_window_is_closed', () => {
		expect(composerMode({ window: { state: 'template_required' }, can_send: true })).toBe('template');
		expect(composerMode({ window: { state: 'open', minutes_left: 192 }, can_send: true })).toBe('text');
	});

	it('nothing_to_send_when_the_person_cannot_be_written_to', () => {
		expect(composerMode({ window: { state: 'open', minutes_left: 192 }, can_send: false })).toBe('blocked');
		expect(blockText('opted_out')).toContain('STOP');
		expect(blockText('do_not_contact')).toContain('not to be contacted');
	});

	it('send_is_disabled_while_sending_or_empty', () => {
		expect(canSubmit('Hello', false, 'text')).toBe(true);
		expect(canSubmit('Hello', true, 'text')).toBe(false);
		expect(canSubmit('   ', false, 'text')).toBe(false);
		expect(canSubmit('Hello', false, 'template')).toBe(false);
		expect(canSubmit('Hello', false, 'blocked')).toBe(false);
	});

	it('enter_sends_and_shift_enter_makes_a_new_line', () => {
		expect(keyAction({ key: 'Enter', shiftKey: false })).toBe('send');
		expect(keyAction({ key: 'Enter', shiftKey: true })).toBe('newline');
		expect(keyAction({ key: 'a', shiftKey: false })).toBe('none');
		// Choosing a character with an input method is not a send.
		expect(keyAction({ key: 'Enter', shiftKey: false, isComposing: true })).toBe('none');
	});

	it('a_refusal_is_said_in_plain_words', () => {
		expect(refusalText('template_required')).toContain('template');
		expect(refusalText('provider_refused', 'WhatsApp is limiting messages from our number for now. Try again later.')).toContain('limiting');
		expect(refusalText('claim_first')).toBe('Claim this person first.');
		expect(refusalText(undefined)).toContain('Try again');
	});
});

describe('the window line and the ticks', () => {
	it('says_how_long_the_rep_can_write_freely', () => {
		expect(windowLine({ state: 'open', minutes_left: 192 })).toBe('You can write freely for 3 h 12 min');
		expect(windowLine({ state: 'template_required' })).toBe('Send a template to start');
		expect(minutesText(45)).toBe('45 min');
		expect(minutesText(120)).toBe('2 h');
		expect(minutesText(1)).toBe('1 min');
	});

	it('shows_sent_delivered_read_and_failed', () => {
		const t = (status: 'queued' | 'sent' | 'delivered' | 'read' | 'failed') => ticks({ direction: 'out', status });
		expect(t('sent')?.glyph).toBe('✓');
		expect(t('delivered')?.glyph).toBe('✓✓');
		expect(t('delivered')?.read).toBe(false);
		expect(t('read')?.read).toBe(true);
		expect(t('failed')?.label).toBe('Not sent');
		expect(ticks({ direction: 'in', status: 'delivered' })).toBeNull();
	});

	it('the_thread_reads_oldest_first_and_remembers_the_newest_incoming', () => {
		const newestFirst = [
			{ direction: 'out' as const, at: '2026-12-01T10:00:00Z' },
			{ direction: 'in' as const, at: '2026-12-01T09:30:00Z' },
			{ direction: 'in' as const, at: '2026-12-01T09:00:00Z' }
		];
		expect(oldestFirst(newestFirst).map((m) => m.at)).toEqual(['2026-12-01T09:00:00Z', '2026-12-01T09:30:00Z', '2026-12-01T10:00:00Z']);
		expect(newestSeen(newestFirst)).toBe('2026-12-01T09:30:00Z');
		expect(newestSeen([])).toBeNull();
	});
});

describe('the template list (owner, 17 Dec)', () => {
	it('says Sending only on the template being sent, and keeps the others pressable', () => {
		expect(templateButton('intro', ['intro'])).toEqual({ label: 'Sending…', disabled: true });
		expect(templateButton('cgi_call_followup', ['intro'])).toEqual({ label: 'Send', disabled: false });
		expect(templateButton('intro', [])).toEqual({ label: 'Send', disabled: false });
	});
});

describe('sends go one after another', () => {
	it('a send asked for while another is going waits for it, and none is dropped', async () => {
		const queue = sendQueue();
		const log: string[] = [];
		let release!: () => void;
		const first = queue(async () => {
			log.push('a start');
			await new Promise<void>((r) => (release = r));
			log.push('a end');
			return 'a';
		});
		const second = queue(async () => {
			log.push('b start');
			return 'b';
		});
		await Promise.resolve();
		expect(log).toEqual(['a start']);
		release();
		expect(await Promise.all([first, second])).toEqual(['a', 'b']);
		expect(log).toEqual(['a start', 'a end', 'b start']);
	});

	it('a failed send does not stop the next', async () => {
		const queue = sendQueue();
		const bad = queue(async () => {
			throw new Error('down');
		});
		await expect(bad).rejects.toThrow('down');
		expect(await queue(async () => 'next')).toBe('next');
	});
});
