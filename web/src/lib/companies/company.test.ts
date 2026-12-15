import { describe, expect, it } from 'vitest';
import { projectDetail, projectLine, sections, stageText, withRep } from './company';

const admin = { studio_caps: ['project.create', 'project.view'] };
const lead = { studio_caps: ['project.view'] };
const sales = { studio_caps: [] as string[] };
const part = { segment: null, sub_segment: null, notes: null };
const client = { client_since: '2026-12-03T10:00:00Z' };
const day = (d: string) => `<${d}>`;

describe('sections', () => {
	it('an Admin sees People, Sales, Projects and Who can sign in on a client', () => {
		expect(sections({ ...client, sales: part }, admin)).toEqual(['people', 'sales', 'projects', 'sign_in']);
	});
	it('a rep who works it sees People, Sales and Projects', () => {
		expect(sections({ ...client, sales: part }, sales)).toEqual(['people', 'sales', 'projects']);
	});
	it('a Lead Artist sees Projects only', () => {
		expect(sections({ ...client, sales: null }, lead)).toEqual(['projects']);
	});
	it('a rep who does not work a client sees Projects only', () => {
		expect(sections({ ...client, sales: null }, sales)).toEqual(['projects']);
	});
	it('a prospect has nobody to sign in', () => {
		expect(sections({ client_since: null, sales: part }, admin)).toEqual(['people', 'sales', 'projects']);
	});
});

describe('stageText', () => {
	it('says Prospect, or Client since the month and year', () => {
		expect(stageText({ client_since: null })).toBe('Prospect');
		expect(stageText({})).toBe('Prospect');
		expect(stageText(client)).toBe('Client since Dec 2026');
	});
	it('reads the month in the studio day', () => {
		// 20:00 UTC on 31 Dec is already 1 Jan in India.
		expect(stageText({ client_since: '2026-12-31T20:00:00Z' })).toBe('Client since Jan 2027');
	});
});

describe('project rows', () => {
	it('a rep reads name, state and delivery, and nothing about delivery without a date', () => {
		expect(projectLine({ name: 'Launch film', state: 'in_production', delivery_on: '2026-12-22' }, day)).toBe('Launch film · In production · delivery <2026-12-22>');
		expect(projectLine({ name: 'Teaser', state: 'setting_up' }, day)).toBe('Teaser · Setting up');
		expect(projectLine({ name: 'Old', state: 'delivered' }, day)).toBe('Old · Delivered');
	});
	it('a studio reader reads the state and delivery beside the link', () => {
		expect(projectDetail({ state: 'delivered', delivery_on: '2026-12-01' }, day)).toBe('Delivered · delivery <2026-12-01>');
	});
});

describe('who else is there', () => {
	it('says with whom, or with nobody yet', () => {
		expect(withRep('Rina')).toBe('with Rina');
		expect(withRep(null)).toBe('with nobody yet');
	});
});
