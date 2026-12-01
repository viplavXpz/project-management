import { describe, expect, it } from 'vitest';
import { cardLine, firstName, homeLayout, nowLine, projectTag, splitNeeds, stepLabel } from './home';
import type { NeedItem, ProgressStep } from './types';

const step = (name: string, status: ProgressStep['status'], current = false): ProgressStep => ({ name, status, current });

function need(extra: Partial<NeedItem>): NeedItem {
	return { key: 'k', kind: 'review', project_id: 'p1', can_act: true, can_finish: true, ...extra } as NeedItem;
}

describe('homeLayout', () => {
	it('one project and nothing waiting is just the card', () => {
		expect(homeLayout([{}], [])).toBe('single');
	});
	it('anything waiting, or more projects, is the full home', () => {
		expect(homeLayout([{}], [{}])).toBe('full');
		expect(homeLayout([{}, {}], [])).toBe('full');
		expect(homeLayout([], [])).toBe('full');
	});
});

describe('firstName', () => {
	it('takes the first word', () => {
		expect(firstName('Maya Rao')).toBe('Maya');
		expect(firstName('  Riya ')).toBe('Riya');
		expect(firstName('Dev')).toBe('Dev');
		expect(firstName('')).toBe('');
	});
});

describe('cardLine', () => {
	it('reads delivery and rounds', () => {
		expect(cardLine({ delivery_date: '2026-12-06', rounds_used: 1, round_limit: 3, extra_rounds: 0 })).toBe(
			'Delivery Sun 6 Dec · Rounds used 1 of 3'
		);
	});
	it('says so when there is no date, and counts extra rounds', () => {
		expect(cardLine({ delivery_date: null, rounds_used: 4, round_limit: 3, extra_rounds: 1 })).toBe(
			'Delivery date to be agreed · Rounds used 3 of 3 + 1 extra'
		);
	});
});

describe('nowLine', () => {
	it('names the current step and counts the done ones', () => {
		const steps = [step('Brief', 'done'), step('Lighting', 'in_progress', true), step('Layout', 'not_started')];
		expect(nowLine(steps)).toBe('Now: Lighting · 1 of 3 done');
	});
	it('has words when everything is done, and none without steps', () => {
		expect(nowLine([step('A', 'done'), step('B', 'done')])).toBe('All 2 done');
		expect(nowLine([])).toBe('');
	});
});

describe('stepLabel', () => {
	it('gives each dot a name and a status', () => {
		expect(stepLabel(step('Lighting', 'in_progress'))).toBe('Lighting, in progress');
		expect(stepLabel(step('Brief', 'done'))).toBe('Brief, done');
		expect(stepLabel(step('Layout', 'not_started'))).toBe('Layout, not started');
	});
});

describe('splitNeeds and projectTag', () => {
	const items = [need({ project_id: 'a' }), need({ project_id: 'b', can_act: false, can_finish: false })];
	it('splits the people can act on from the ones a client lead handles', () => {
		const { act, waiting } = splitNeeds(items);
		expect(act.map((n) => n.project_id)).toEqual(['a']);
		expect(waiting.map((n) => n.project_id)).toEqual(['b']);
	});
	it('tags a card by what waits on its project', () => {
		expect(projectTag('a', items)).toBe('needs');
		expect(projectTag('b', items)).toBe('waiting');
		expect(projectTag('c', items)).toBeNull();
	});
});

describe('wording', () => {
	it('never says overdue or late', () => {
		const text = [
			cardLine({ delivery_date: '2026-01-01', rounds_used: 3, round_limit: 3, extra_rounds: 0 }),
			nowLine([step('A', 'not_started', true)])
		]
			.join(' ')
			.toLowerCase();
		expect(text).not.toMatch(/overdue|late/);
	});
});
