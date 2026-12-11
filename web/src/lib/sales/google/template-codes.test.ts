import { describe, expect, it } from 'vitest';
import { INSERTS, SAMPLE, fillSample, insertCode } from './template-codes';

describe('the Insert buttons write the existing codes at the cursor (UI review finding 12)', () => {
	it('are First name, Company and My name', () => {
		expect(INSERTS).toEqual([
			{ label: 'First name', code: '{{first_name|there}}' },
			{ label: 'Company', code: '{{company}}' },
			{ label: 'My name', code: '{{rep_name}}' }
		]);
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
	it('is Anita at Brightleaf Appliances, from the signed-in person', () => {
		expect(SAMPLE('Asha Rao')).toEqual({ first_name: 'Anita', company: 'Brightleaf Appliances', rep_name: 'Asha Rao' });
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
