/**
 * The codes of every sales template, email, brochure and WhatsApp alike (UI review 2.3): one
 * syntax, `{{first_name}}`, with an optional fallback after `|` (`{{first_name|there}}`), and one
 * set of plain names ("First name", "Company", "My name") that the editors show as chips instead
 * of the braces. The old WhatsApp form `{first_name}` is still read and written back the new way.
 * Mirrors the server (`domain::sales::google::templates` fills email; `domain::sales::chat::
 * templates` reads both forms for WhatsApp): an empty value takes the fallback, an unknown code
 * stays as written. Pure, so the unit tests run it.
 */

/** The codes, in the order the insert chips show them. */
export const CODES = [
	{ code: 'first_name', label: 'First name' },
	{ code: 'company', label: 'Company' },
	{ code: 'rep_name', label: 'My name' }
] as const;

export type Code = (typeof CODES)[number]['code'];

/** A code's plain name ("My name" for `rep_name`). */
export const CODE_LABEL: Record<Code, string> = { first_name: 'First name', company: 'Company', rep_name: 'My name' };

export function isCode(s: string): s is Code {
	return s === 'first_name' || s === 'company' || s === 'rep_name';
}

/** What an email or brochure insert chip writes: the first name falls back to "there". */
export const INSERTS = [
	{ label: 'First name', code: '{{first_name|there}}' },
	{ label: 'Company', code: '{{company}}' },
	{ label: 'My name', code: '{{rep_name}}' }
] as const;

/** A code as it is stored. */
export function codeText(code: string, fallback?: string): string {
	return fallback === undefined ? `{{${code}}}` : `{{${code}|${fallback}}}`;
}

/** A piece of a template's text: words, or one known code. */
export type Piece = { text: string } | { code: Code; fallback?: string };

/** The text cut into words and known codes (`{{code}}`, `{{code|fallback}}`, old `{code}`). An
 *  unknown code stays in the words, as written. */
export function pieces(text: string): Piece[] {
	const out: Piece[] = [];
	const re = /\{\{([^{}]*)\}\}|\{([a-z_]+)\}/g;
	let last = 0;
	let m: RegExpExecArray | null;
	const words = (s: string) => {
		if (!s) return;
		const prev = out[out.length - 1];
		if (prev && 'text' in prev) prev.text += s;
		else out.push({ text: s });
	};
	while ((m = re.exec(text))) {
		let code: string;
		let fallback: string | undefined;
		if (m[1] !== undefined) {
			const bar = m[1].indexOf('|');
			code = (bar < 0 ? m[1] : m[1].slice(0, bar)).trim();
			fallback = bar < 0 ? undefined : m[1].slice(bar + 1).trim();
		} else {
			code = m[2];
		}
		words(text.slice(last, m.index));
		if (isCode(code)) out.push(fallback === undefined ? { code } : { code, fallback });
		else words(m[0]);
		last = m.index + m[0].length;
	}
	words(text.slice(last));
	return out;
}

/** The text with every known code written the one way (`{{code}}`); old `{code}` included. */
export function normalizeCodes(text: string): string {
	return pieces(text)
		.map((p) => ('text' in p ? p.text : codeText(p.code, p.fallback)))
		.join('');
}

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
	return pieces(text)
		.map((p) => {
			if ('text' in p) return p.text;
			const value = vars[p.code].trim();
			return value !== '' ? value : (p.fallback ?? '');
		})
		.join('');
}
