import { describe, expect, it } from 'vitest';
import { CODES, CODE_LABEL, EMAIL_CODES, FIELDS, INSERTS, SAMPLE, WHATSAPP_CODE_NAMES, codesWithoutFallback, emailTokens, fillSample, insertCode, normalizeCodes, pieces } from './template-codes';

describe('the Insert buttons write the existing codes at the cursor (UI review finding 12)', () => {
	it('keep_the_old_three_as_they_were', () => {
		expect(INSERTS.find((i) => i.label === 'First name')).toEqual({ label: 'First name', code: '{{first_name|there}}' });
		expect(INSERTS.find((i) => i.label === 'Company')).toEqual({ label: 'Company', code: '{{company}}' });
		expect(INSERTS.find((i) => i.label === 'My name')).toEqual({ label: 'My name', code: '{{rep_name}}' });
	});

	it('are_a_chip_for_every_code_with_a_short_plain_name', () => {
		expect(INSERTS.map((i) => i.label)).toEqual([
			'First name', 'Last name', 'Full name', 'Job title', 'Company', 'Website', 'Location', 'Status',
			'Follow-up date', 'Meeting date', 'Meeting time', 'Meeting day', 'Meeting time in words', 'Meet link', 'My name', 'My job title', 'My email', 'My phone'
		]);
		expect(INSERTS).toHaveLength(FIELDS.length);
		expect(INSERTS.find((i) => i.label === 'My phone')?.code).toBe('{{rep_phone}}');
		expect(INSERTS.find((i) => i.label === 'Full name')?.code).toBe('{{full_name|there}}');
		expect(EMAIL_CODES.map((c) => c.code)).toEqual(FIELDS.map((f) => f.code));
	});

	it('leave_whatsapp_with_its_three', () => {
		expect(CODES.map((c) => c.code)).toEqual(['first_name', 'company', 'rep_name']);
		// WhatsApp reads only its own codes as chips; the others stay words there.
		expect(pieces('Hi {{last_name}} {{first_name}}', WHATSAPP_CODE_NAMES)).toEqual([{ text: 'Hi {{last_name}} ' }, { code: 'first_name' }]);
		expect(pieces('Hi {{last_name}}')).toEqual([{ text: 'Hi ' }, { code: 'last_name' }]);
	});

	it('put the code where the cursor is and leave the cursor after it', () => {
		expect(insertCode('Hi , bye', 3, 3, '{{company}}')).toEqual({ text: 'Hi {{company}}, bye', caret: 14 });
	});

	it('replace what is selected', () => {
		expect(insertCode('Hi NAME, bye', 3, 7, '{{first_name|there}}')).toEqual({ text: 'Hi {{first_name|there}}, bye', caret: 23 });
	});

	it('go at the end when nothing was ever focused', () => {
		expect(insertCode('Hi ', null, null, '{{company}}')).toEqual({ text: 'Hi {{company}}', caret: 14 });
	});
});

describe('the preview is filled for a sample person', () => {
	it('is Anita at Brightleaf Appliances, from the signed-in person, with a value for every code', () => {
		const s = SAMPLE('Asha Rao');
		expect(s).toMatchObject({ first_name: 'Anita', company: 'Brightleaf Appliances', rep_name: 'Asha Rao', follow_up_date: 'Fri 18 Dec', meeting_time: '3:00 pm' });
		expect(Object.keys(s).sort()).toEqual(FIELDS.map((f) => f.code).sort());
		expect(Object.values(s).every((v) => v.trim() !== '')).toBe(true);
		expect(CODE_LABEL.rep_phone).toBe('My phone');
	});

	it('fills every code, with the fallback only when the value is empty', () => {
		const v = SAMPLE('Asha Rao');
		expect(fillSample('Hi {{first_name|there}}, films for {{ company }}.\n{{rep_name}}', v)).toBe('Hi Anita, films for Brightleaf Appliances.\nAsha Rao');
		expect(fillSample('Hi {{first_name|there}}', { ...v, first_name: '' })).toBe('Hi there');
	});

	it('leaves a code it does not know as written', () => {
		expect(fillSample('Deal {{deal_size}}', SAMPLE('Asha'))).toBe('Deal {{deal_size}}');
	});
});

describe('codes are read the way the server reads them', () => {
	it('reads_a_code_and_its_fallback_and_ignores_the_single_brace_form', () => {
		expect(emailTokens('Hi {{ first_name | there }}, {{company}} {company} {{last_name|}} {{oops')).toEqual([
			{ code: 'first_name', fallback: 'there' },
			{ code: 'company' },
			{ code: 'last_name', fallback: '' }
		]);
	});

	it('writes_every_known_code_the_one_way_and_leaves_unknown_ones', () => {
		expect(normalizeCodes('Hi {{ meeting_time }} {rep_phone} {{deal}}')).toBe('Hi {{meeting_time}} {{rep_phone}} {{deal}}');
	});

	it('lists_the_known_codes_with_no_fallback_once_each', () => {
		expect(codesWithoutFallback('Films for {{company}}', 'Hi {{first_name|there}}, {{company}} {{last_name}} {{deal}} {{rep_phone|}}')).toEqual([
			{ code: 'company', label: 'Company' },
			{ code: 'last_name', label: 'Last name' }
		]);
		expect(codesWithoutFallback('Hi {{first_name|there}}')).toEqual([]);
	});

	it('fills_the_new_codes_in_the_preview', () => {
		expect(fillSample('{{full_name}} of {{company_website}} on {{meeting_date}} at {{meeting_time}}, {{rep_phone}}', SAMPLE('Asha'))).toBe(
			'Anita Rao of brightleaf.example on Mon 21 Dec at 3:00 pm, +91 98765 43210'
		);
	});
});
