/**
 * The codes of email and brochure templates (`{{first_name|there}}`, `{{company}}`, `{{rep_name}}`),
 * the buttons that insert them and the sample the preview is filled with (UI review finding 12).
 * Mirrors the server's filler (`domain::sales::google::templates`): an empty value takes the
 * fallback after `|`, an unknown code stays as written. Pure, so the unit tests run it.
 */

export const INSERTS = [
	{ label: 'First name', code: '{{first_name|there}}' },
	{ label: 'Company', code: '{{company}}' },
	{ label: 'My name', code: '{{rep_name}}' }
] as const;

/** `code` written into `text` over the selection (or at the end when there was no field to ask);
 *  where the caret goes after it. */
export function insertCode(text: string, start: number | null, end: number | null, code: string): { text: string; caret: number } {
	const from = start ?? text.length;
	const to = end ?? from;
	return { text: text.slice(0, from) + code + text.slice(to), caret: from + code.length };
}

export type Sample = { first_name: string; company: string; rep_name: string };

/** The sample person the preview shows: "Anita at Brightleaf Appliances", from the signed-in person. */
export function SAMPLE(repName: string): Sample {
	return { first_name: 'Anita', company: 'Brightleaf Appliances', rep_name: repName };
}

/** The template as the sample person would get it. */
export function fillSample(text: string, vars: Sample): string {
	return text.replace(/\{\{([^{}]*)\}\}/g, (whole, inner: string) => {
		const [rawName, fallback] = inner.split('|', 2);
		const name = rawName.trim();
		if (name !== 'first_name' && name !== 'company' && name !== 'rep_name') return whole;
		const value = vars[name].trim();
		return value !== '' ? value : (fallback ?? '').trim();
	});
}
