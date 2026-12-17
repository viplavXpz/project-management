import { describe, expect, it } from 'vitest';
import {
	REP_POOL,
	addLeadDescription,
	addLeadPowers,
	addedText,
	apolloCostLine,
	apolloLabel,
	apolloWants,
	leadBody,
	repOptions,
	type LeadForm
} from './add-lead';

const blank: LeadForm = {
	name: '',
	company: '',
	website: '',
	companyLocation: '',
	checkCompany: true,
	jobTitle: '',
	phones: [''],
	checkPhones: true,
	email: '',
	linkedin: '',
	location: '',
	source: '',
	note: '',
	next: { on: '', time: '', action: 'call', waitingFor: '' },
	rep: REP_POOL,
	list: ''
};
const rep = { assign: false, apollo: false };
const lead = { assign: true, apollo: true };

describe('who sees what on Add lead', () => {
	it('gives Rep and List to the sales lead and Admins, Apollo to those who may import', () => {
		expect(addLeadPowers({ sales_caps: ['sales.assign', 'sales.see_all', 'sales.import'] })).toEqual(lead);
		expect(addLeadPowers({ sales_caps: ['sales.assign'] })).toEqual({ assign: false, apollo: false });
		expect(addLeadPowers(null)).toEqual(rep);
	});
	it('tells a rep the lead is theirs, and says nothing to the sales lead', () => {
		expect(addLeadDescription(rep)).toBe('It will be your lead.');
		expect(addLeadDescription(lead)).toBeUndefined();
	});
	it('offers nobody yet first, then the reps', () => {
		expect(repOptions([{ user_id: 'r1', name: 'Ravi Rep' }])).toEqual([
			{ value: REP_POOL, label: 'Nobody yet: shared out with the fresh leads' },
			{ value: 'r1', label: 'Ravi Rep' }
		]);
	});
});

describe('leadBody', () => {
	it('sends the name only when nothing else is given (the source is the server’s “Added by hand”)', () => {
		expect(leadBody({ ...blank, name: '  Anita Rao ' }, rep)).toEqual({ name: 'Anita Rao' });
		expect(leadBody({ ...blank, name: 'Anita', source: 'Added by hand' }, rep)).toEqual({ name: 'Anita' });
	});

	it('sends everything typed, the first number as the main one', () => {
		const body = leadBody(
			{
				...blank,
				name: 'Priya Shah',
				company: 'Nordwind Studio',
				website: ' nordwind.de ',
				companyLocation: 'Hamburg, Germany',
				jobTitle: 'Head of Marketing',
				phones: ['+49 40 1234 5678', '', '98765 01234'],
				email: 'priya@nordwind.de',
				linkedin: 'linkedin.com/in/priya',
				location: 'Hamburg, Germany',
				source: 'Referral',
				note: 'Met at the fair.',
				next: { on: '2026-12-18', time: '10:30', action: 'email', waitingFor: 'Brochure feedback' }
			},
			rep
		);
		expect(body).toEqual({
			name: 'Priya Shah',
			company_name: 'Nordwind Studio',
			company: { website: 'nordwind.de', location: 'Hamburg, Germany' },
			check_company: true,
			job_title: 'Head of Marketing',
			phones: [
				{ raw: '+49 40 1234 5678', is_main: true },
				{ raw: '98765 01234', is_main: false }
			],
			check_phones: true,
			email: 'priya@nordwind.de',
			linkedin_url: 'linkedin.com/in/priya',
			location: 'Hamburg, Germany',
			data_source: 'Referral',
			note: 'Met at the fair.',
			next_action: { on: '2026-12-18', time: '10:30:00', action: 'email', waiting_for: 'Brochure feedback' }
		});
	});

	it('names a picked or fixed company by id, with no new company facts', () => {
		const picked = leadBody({ ...blank, name: 'A', company: 'Nord Home', website: 'x.com', picked: { id: 'c1', name: 'Nord Home' } }, rep);
		expect(picked).toEqual({ name: 'A', company_id: 'c1' });
		expect(leadBody({ ...blank, name: 'A', companyId: 'c2', company: 'ignored' }, rep)).toEqual({ name: 'A', company_id: 'c2' });
	});

	it('keeps a near name as a new company once asked, and a doubtful number once asked', () => {
		const body = leadBody({ ...blank, name: 'A', company: 'Nord Home Pvt Ltd', checkCompany: false, phones: ['12345'], checkPhones: false }, rep);
		expect(body).toEqual({ name: 'A', company_name: 'Nord Home Pvt Ltd', phones: [{ raw: '12345', is_main: true }] });
	});

	it('sends the rep and the list only for those who may assign, and never the pool', () => {
		const f = { ...blank, name: 'A', rep: 'r1', list: 'l1' };
		expect(leadBody(f, lead)).toEqual({ name: 'A', owner_id: 'r1', list_id: 'l1' });
		expect(leadBody(f, rep)).toEqual({ name: 'A' });
		expect(leadBody({ ...f, rep: REP_POOL, list: '' }, lead)).toEqual({ name: 'A' });
	});

	it('leaves the time out of a next action at any time', () => {
		expect(leadBody({ ...blank, name: 'A', next: { on: '2026-12-18', time: '', action: 'call', waitingFor: ' ' } }, rep).next_action).toEqual({
			on: '2026-12-18',
			action: 'call'
		});
	});
});

describe('Apollo on Add lead', () => {
	const r = { set_up: true, rates: { email: 1, phone: 8 }, phones_reachable: true };

	it('looks only for what is not typed', () => {
		expect(apolloWants(r, { email: '', phones: [''] })).toEqual({ email: true, phone: true });
		expect(apolloWants(r, { email: 'a@b.c', phones: [''] })).toEqual({ email: false, phone: true });
		expect(apolloWants(r, { email: '', phones: ['98765 01234'] })).toEqual({ email: true, phone: false });
		expect(apolloWants({ ...r, phones_reachable: false }, { email: '', phones: [''] })).toEqual({ email: true, phone: false });
		expect(apolloWants({ ...r, set_up: false }, { email: '', phones: [''] })).toEqual({ email: false, phone: false });
		expect(apolloWants(null, { email: '', phones: [''] })).toEqual({ email: false, phone: false });
	});

	it('says the cost in the Find button’s words', () => {
		expect(apolloCostLine(r, { email: true, phone: true })).toBe(
			'Up to 1 email credit and 8 phone credits (Apollo charges only for what it finds). Runs after Add.'
		);
		expect(apolloCostLine(r, { email: false, phone: true })).toBe('Up to 8 phone credits (Apollo charges only for what it finds). Runs after Add.');
		expect(apolloCostLine({ ...r, rates: { email: 2, phone: 1 } }, { email: true, phone: false })).toBe(
			'Up to 2 email credits (Apollo charges only for what it finds). Runs after Add.'
		);
		expect(apolloCostLine(r, { email: false, phone: false })).toBe('');
	});

	it('names what it will look for', () => {
		expect(apolloLabel({ email: true, phone: true })).toBe('Find their number and email with Apollo');
		expect(apolloLabel({ email: false, phone: true })).toBe('Find their number with Apollo');
		expect(apolloLabel({ email: true, phone: false })).toBe('Find their email with Apollo');
	});
});

it('says who was added', () => {
	expect(addedText(' Priya Shah ')).toBe('Priya Shah added');
	expect(addedText('')).toBe('Lead added');
});
