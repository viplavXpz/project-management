import { describe, expect, it } from 'vitest';
import { applyTemplate, sendBlock, unknownWarning, type TemplateChoice } from './composer';

const intro: TemplateChoice = {
	id: 't1',
	kind: 'email',
	name: 'Intro',
	subject: 'Films for Brightleaf',
	body: 'Hi Anita, {{deal_size}}',
	unknown_tokens: ['deal_size'],
	has_attachment: false,
	link: null
};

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
