import { describe, expect, it } from 'vitest';
import { bannerPowers, deliveryMove, keepOnlyLine, onHoldLine, refusedText, resumeLine, shown, suggestionLine, suggestionTitle, workingDays, type MoveView, type Suggestion } from './delays';

const today = '2027-01-07';
const move = (name: string, kind: 'review' | 'internal' | 'delivery', from: string, to: string): MoveView => ({
	milestone_id: name,
	milestone_name: name,
	kind,
	from,
	to,
	start_to: to,
	end_to: to,
	agreed: kind !== 'internal'
});
const moves = [
	move('Look review', 'review', '2027-01-04', '2027-01-07'),
	move('Grade', 'internal', '2027-01-12', '2027-01-15'),
	move('Hero film review', 'review', '2027-01-15', '2027-01-20'),
	move('Delivery', 'delivery', '2027-01-22', '2027-01-27')
];
const late: Suggestion = {
	cause: 'client_late',
	subject: 'v1',
	milestone_id: 'm1',
	milestone_name: 'Look review',
	client_number: 2,
	due_on: '2027-01-04',
	arrived_on: '2027-01-07',
	days: 3,
	moves,
	asks_client: false,
	tells_client: true
};

describe('delay words', () => {
	it('names_the_late_answer_and_what_moves', () => {
		expect(suggestionTitle(late, 'Brightleaf', today)).toBe('Brightleaf’s feedback on Look review came 3 days late');
		expect(suggestionLine(late, today)).toBe('Due Mon 4 Jan, arrived Thu 7 Jan. 3 working days still to move in the plan: move Look review and the 3 steps after it?');
		expect(deliveryMove(moves, today)).toBe('Delivery Fri 22 Jan → Wed 27 Jan');
		expect(deliveryMove(moves.slice(0, 2), today)).toBe('Delivery stays as it is');
	});

	it('says_a_late_answer_still_awaited_and_a_late_step_of_the_studio', () => {
		// Two of the three days were moved already: the title keeps the whole count, as the row says it.
		const waiting = { ...late, arrived_on: null, days: 1 };
		expect(suggestionTitle(waiting, 'Brightleaf', today)).toBe('Brightleaf’s feedback on Look review is 3 days late');
		expect(suggestionLine(waiting, today)).toContain('1 working day still to move');
		expect(suggestionLine(waiting, today)).toContain('Dates are suggested when it arrives');
		const studio: Suggestion = { ...late, cause: 'studio_late', arrived_on: null, asks_client: true };
		expect(suggestionTitle(studio, 'Brightleaf', today)).toBe('Look review is late');
		expect(suggestionLine(studio, today)).toBe('It was due Mon 4 Jan and is not done yet. When will it be?');
	});

	it('says_why_nothing_can_move_and_never_shows_a_raw_code', () => {
		expect(refusedText('past_delivery', 'Brightleaf')).toBe('A step would land after delivery, so delivery has to move too.');
		expect(refusedText('plan_sent', 'Brightleaf')).toContain('The plan is with Brightleaf');
		expect(refusedText('something_new', 'Brightleaf')).not.toContain('something_new');
		expect(refusedText(null, 'Brightleaf')).toBe('');
	});

	it('words_the_pause_and_the_resume', () => {
		expect(onHoldLine('2027-01-11', '2027-01-25')).toBe('On hold since Mon 11 Jan');
		expect(resumeLine('2027-01-11', 10, '2027-01-25')).toBe('On hold from Mon 11 Jan to today: 10 working days. Move every open step by 10 working days?');
		expect(resumeLine('2027-01-11', 10, '2027-01-25', false)).toBe('On hold from Mon 11 Jan to today: 10 working days. The dates stay as they are.');
		expect(resumeLine('2027-01-25', 0, '2027-01-25')).toContain('no date moves');
		expect(workingDays(1)).toBe('1 working day');
	});

	it('a_colleague_may_keep_but_not_move', () => {
		// B19: an assigned artist keeps the dates (nothing reaches the client); only the Lead moves
		// them or asks the client.
		const colleague = { can_move: false, can_keep: true };
		expect(bannerPowers(colleague)).toEqual({ move: false, keep: true, any: true });
		expect(keepOnlyLine('Ari', 'Brightleaf')).toBe('Ari moves the dates or asks Brightleaf.');
		expect(keepOnlyLine(null, 'Brightleaf')).toBe('The project’s Lead moves the dates or asks Brightleaf.');
		expect(bannerPowers({ can_move: true, can_keep: true })).toEqual({ move: true, keep: true, any: true });
		// Archived or a preview: no button at all; nobody with neither power acts either.
		expect(bannerPowers({ can_move: true, can_keep: true }, true)).toEqual({ move: false, keep: false, any: false });
		expect(bannerPowers({ can_move: false, can_keep: false }).any).toBe(false);
		expect(bannerPowers(null).any).toBe(false);
	});

	it('sends_back_what_it_showed', () => {
		expect(shown(moves.slice(0, 1))).toEqual([{ milestone_id: 'Look review', to: '2027-01-07' }]);
	});
});
