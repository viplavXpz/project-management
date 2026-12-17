import { describe, expect, it } from 'vitest';
import { applyTemplate, emailBoxOpen, overwritesDraft, sendBlock, sendRequest, unknownWarning, type TemplateChoice } from './composer';
import { fileProblem, sizeText } from './files';

const intro: TemplateChoice = {
	id: 't1',
	name: 'Intro',
	subject: 'Films for Brightleaf',
	body: 'Hi Anita, {{deal_size}}',
	unknown_tokens: ['deal_size'],
	files: []
};

const pdf = { id: 'f1', file_name: 'Xperienz brochure.pdf', content_type: 'application/pdf', bytes: 2 * 1024 * 1024 };
const sheet = { id: 'f2', file_name: 'Rates.xlsx', content_type: 'application/vnd.ms-excel', bytes: 40 * 1024 };
const brochure: TemplateChoice = { ...intro, id: 't2', name: 'Brochure', unknown_tokens: [], files: [pdf, sheet] };

describe('the email composer', () => {
	it('choosing_a_template_fills_subject_and_body', () => {
		const d = applyTemplate({ ...intro, unknown_tokens: [] });
		expect(d.subject).toBe('Films for Brightleaf');
		expect(d.body).toBe('Hi Anita, {{deal_size}}');
		expect(d.templateId).toBe('t1');
		expect(d.warning).toBeNull();
	});

	it('an_unknown_token_shows_a_warning_line', () => {
		expect(applyTemplate(intro).warning).toBe(
			'This template has a part the tool cannot fill: {{deal_size}}. Change it before sending.'
		);
		expect(unknownWarning(['a', 'b'])).toBe(
			'This template has parts the tool cannot fill: {{a}}, {{b}}. Change them before sending.'
		);
		expect(unknownWarning([])).toBeNull();
	});

	it('send_is_disabled_with_the_reason_when_can_send_is_false', () => {
		const draft = { subject: 'Hi', body: 'Text' };
		expect(sendBlock({ can_send: false, why_not: 'bounced' }, draft)).toBe('Email to this address bounced.');
		expect(sendBlock({ can_send: false, why_not: 'not_connected' }, draft)).toBe(
			'Connect Google to send email from your own address.'
		);
		expect(sendBlock({ can_send: false, why_not: 'needs_reconnect' }, draft)).toBe(
			'Google stopped accepting the connection. Reconnect Google.'
		);
		expect(sendBlock({ can_send: true, why_not: null }, { subject: ' ', body: 'x' })).toBe('Add a subject.');
		expect(sendBlock({ can_send: true, why_not: null }, { subject: 'x', body: '' })).toBe('Write a message.');
		expect(sendBlock({ can_send: true, why_not: null }, draft)).toBeNull();
	});
});

describe('a template’s files (17 Dec: the brochure is the "Brochure" template)', () => {
	it('choosing_a_template_puts_its_files_on_the_email', () => {
		const d = applyTemplate(brochure);
		expect(d.files.map((f) => f.file_name)).toEqual(['Xperienz brochure.pdf', 'Rates.xlsx']);
		// A copy: taking one off this email leaves the template as it is.
		d.files.pop();
		expect(brochure.files).toHaveLength(2);
	});

	it('the_send_names_the_files_still_on_the_email', () => {
		const d = { ...applyTemplate(brochure), files: [pdf] };
		expect(sendRequest(d, null)).toEqual({
			subject: 'Films for Brightleaf',
			body: 'Hi Anita, {{deal_size}}',
			template_id: 't2',
			attachment_ids: ['f1']
		});
		// Every file taken off: an empty list, so none go.
		expect(sendRequest({ ...d, files: [] }, 'th1')).toMatchObject({ thread_id: 'th1', attachment_ids: [] });
		// No template: no files at all.
		expect(sendRequest({ subject: ' Hi ', body: 'x', templateId: null, files: [] }, null)).toEqual({ subject: 'Hi', body: 'x' });
	});

	it('a_file_is_refused_before_upload_with_the_reason', () => {
		expect(fileProblem({ name: 'setup.exe', size: 10 }, [])).toMatch(/cannot be sent/);
		expect(fileProblem({ name: 'big.pdf', size: 16 * 1024 * 1024 }, [])).toBe('big.pdf is larger than 15 MB.');
		expect(fileProblem({ name: 'more.pdf', size: 9 * 1024 * 1024 }, [{ ...pdf, bytes: 10 * 1024 * 1024 }])).toMatch(/Gmail sends 17 MB/);
		expect(fileProblem({ name: 'Deck.PPTX', size: 1024 }, [pdf])).toBeNull();
		expect(sizeText(40 * 1024)).toBe('40 KB');
		expect(sizeText(2 * 1024 * 1024)).toBe('2.0 MB');
	});
});

describe('the draft the rep typed (review, 17 Dec)', () => {
	it('asks before a template replaces words the rep wrote', () => {
		expect(overwritesDraft({ subject: '', body: '' }, null)).toBe(false);
		expect(overwritesDraft({ subject: 'Hi', body: '' }, null)).toBe(true);
		expect(overwritesDraft({ subject: '', body: 'Some words' }, null)).toBe(true);
		// What a template put there, untouched, can go without asking.
		expect(overwritesDraft({ subject: 'Films', body: 'Hi Anita' }, { subject: 'Films', body: 'Hi Anita' })).toBe(false);
		expect(overwritesDraft({ subject: 'Films', body: 'Hi Anita, see you' }, { subject: 'Films', body: 'Hi Anita' })).toBe(true);
	});

	it('knows when the Email box cannot open, so a template asked for is dropped', () => {
		const view = { can_send: true, why_not: null, google: { state: 'connected' } };
		expect(emailBoxOpen(view, '')).toBe(true);
		expect(emailBoxOpen(null, '')).toBe(false);
		expect(emailBoxOpen(view, 'no email address')).toBe(false);
		expect(emailBoxOpen({ ...view, google: { state: 'not_connected' } }, '')).toBe(false);
		expect(emailBoxOpen({ ...view, can_send: false, why_not: 'opted_out' }, '')).toBe(false);
	});
});
