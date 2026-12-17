import { describe, expect, it } from 'vitest';
import { OPENING, examples } from './examples';

describe('examples', () => {
	it('offers what a Lead may do, three at most, changes first', () => {
		const lead = ['project.create', 'milestone.edit', 'task.assign', 'project.view'];
		const got = examples(lead);
		expect(got).toHaveLength(3);
		expect(got[0]).toMatch(/^Create a project/);
		expect(got[1]).toMatch(/^Add a Lighting milestone/);
	});

	it('offers an artist only what they may ask', () => {
		expect(examples(['project.view', 'work.status_own'])).toEqual(["What's due for me this week?"]);
		expect(examples(undefined)).toEqual(["What's due for me this week?"]);
	});

	it('says that nothing changes before Confirm', () => {
		expect(OPENING).toContain('Nothing changes until you press Confirm');
	});
});
