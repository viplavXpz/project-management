import { describe, expect, it } from 'vitest';
import { GUIDES } from './catalogue';
import { guideAllowed, offered } from './visible';

describe('the catalogue', () => {
	it('has the ten walk-throughs with the ids, titles and rights of the plan', () => {
		expect(GUIDES.map((g) => [g.id, g.title, g.needs ?? null])).toEqual([
			['add-files', 'Add files for client review', 'version.upload'],
			['share-version', 'Share a version with the client', 'version.share'],
			['send-plan', 'Send the plan', 'plan.send'],
			['invite-client', 'Invite a client person', 'client.invite'],
			['assign-artists', 'Put artists on milestones', 'task.assign'],
			['record-decision', "Record a client's decision made outside the portal", 'client_decision.record'],
			['move-dates', "Move a milestone's dates", 'milestone.edit'],
			['upload-fix', 'Upload a new version that fixes comments', 'version.upload'],
			['mark-fix-done', 'Mark a fix done', 'work.status_own'],
			['final-files', "Find a project's final files", null]
		]);
	});

	it('gives every walk-through a one-line "when" and at least one step', () => {
		for (const g of GUIDES) {
			expect(g.when, g.id).toMatch(/^Use when [^\n]+\.$/);
			expect(g.steps.length, g.id).toBeGreaterThan(0);
			for (const s of g.steps) expect(s.text.length, `${g.id} ${s.target}`).toBeGreaterThan(5);
		}
	});
});

describe('guideAllowed', () => {
	const send = { needs: 'plan.send' };
	it('lets anyone at the studio see a walk-through that needs nothing', () => {
		expect(guideAllowed({}, { side: 'studio' })).toBe(true);
	});
	it('needs the right studio-wide or on a project', () => {
		expect(guideAllowed(send, { side: 'studio', studio_caps: ['plan.send'] })).toBe(true);
		expect(guideAllowed(send, { side: 'studio', studio_caps: [], project_caps: { p1: ['plan.send'] } })).toBe(true);
		expect(guideAllowed(send, { side: 'studio', studio_caps: ['version.upload'], project_caps: { p1: [] } })).toBe(false);
		expect(guideAllowed(send, null)).toBe(false);
	});
	it('offers a client none, whatever their rights', () => {
		// A client lead holds client.invite and final.download on their project.
		const lead = { side: 'client', studio_caps: [], project_caps: { p1: ['client.invite', 'final.download', 'project.view'] } };
		expect(GUIDES.filter((g) => guideAllowed(g, lead))).toEqual([]);
		expect(guideAllowed({}, lead)).toBe(false);
		expect(guideAllowed({}, null)).toBe(false);
		expect(guideAllowed({}, {})).toBe(false);
	});
});

describe('offered (UI audit 23 Dec, no. 54)', () => {
	it('offers a walk-through on a project only to someone with a project to show it on', () => {
		const rep = { side: 'studio', studio_caps: [], project_caps: {} };
		expect(offered(GUIDES, rep, 0).map((g) => g.id)).toEqual([]);
		expect(offered(GUIDES, rep, 1).map((g) => g.id)).toEqual(['final-files']);
	});
	it('keeps a walk-through that starts on My work without a project', () => {
		const artist = { side: 'studio', studio_caps: ['work.status_own'] };
		expect(offered(GUIDES, artist, 0).map((g) => g.id)).toEqual(['mark-fix-done']);
	});
});
