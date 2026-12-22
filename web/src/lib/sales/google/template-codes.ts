/**
 * The codes of every sales template, email, brochure and WhatsApp alike (UI review 2.3): one
 * syntax, `{{first_name}}`, with an optional fallback after `|` (`{{first_name|there}}`), and one
 * set of plain names ("First name", "Company", "My name") that the editors show as chips instead
 * of the braces. The old WhatsApp form `{first_name}` is still read and written back the new way.
 * Mirrors the server (`domain::sales::google::templates` fills email; `domain::sales::chat::
 * templates` reads both forms for WhatsApp): an empty value takes the fallback, an unknown code
 * stays as written. An email code with no value and no fallback stops the send (the composer says
 * which; the server refuses too). Email has eighteen codes (`FIELDS`); a WhatsApp template a rep
 * sends has three (`CODES`), and a meeting reminder's also the meeting's time and link. Pure, so
 * the unit tests run it.
 */

/** Every email code: its name, its short plain name, whose value it is, and the fallback the
 *  "add a fallback" hint suggests. Mirrors `FIELDS` of `domain::sales::google::templates` (a Rust
 *  test reads this file to keep the two in step). */
export const FIELDS = [
	{ code: 'first_name', label: 'First name', whose: 'lead', example: 'there' },
	{ code: 'last_name', label: 'Last name', whose: 'lead', example: '' },
	{ code: 'full_name', label: 'Full name', whose: 'lead', example: 'there' },
	{ code: 'designation', label: 'Job title', whose: 'lead', example: 'your role' },
	{ code: 'company', label: 'Company', whose: 'lead', example: 'your company' },
	{ code: 'company_website', label: 'Website', whose: 'lead', example: 'your website' },
	{ code: 'location', label: 'Location', whose: 'lead', example: 'your city' },
	{ code: 'status', label: 'Status', whose: 'lead', example: 'in progress' },
	{ code: 'follow_up_date', label: 'Follow-up date', whose: 'lead', example: 'soon' },
	{ code: 'meeting_date', label: 'Meeting date', whose: 'lead', example: 'our meeting' },
	{ code: 'meeting_time', label: 'Meeting time', whose: 'lead', example: 'the agreed time' },
	{ code: 'meeting_day', label: 'Meeting day', whose: 'lead', example: 'the day we agreed' },
	{ code: 'meeting_when', label: 'Meeting time in words', whose: 'lead', example: 'at the agreed time' },
	{ code: 'meet_link', label: 'Meet link', whose: 'lead', example: '' },
	{ code: 'rep_name', label: 'My name', whose: 'rep', example: 'the team' },
	{ code: 'rep_job_title', label: 'My job title', whose: 'rep', example: '' },
	{ code: 'rep_email', label: 'My email', whose: 'rep', example: 'our team email' },
	{ code: 'rep_phone', label: 'My phone', whose: 'rep', example: 'our office line' }
] as const;

/** The codes of an email. */
export type EmailCode = (typeof FIELDS)[number]['code'];
/** Every code with a chip, a WhatsApp template's own included. */
export type Code = EmailCode | 'meeting_at' | 'lead_email';

/** The codes an email template has, in the order the insert chips show them. */
export const EMAIL_CODES: readonly { code: Code; label: string }[] = FIELDS;

/** The three codes a WhatsApp template has (the server fills no more there). */
export const CODES = [
	{ code: 'first_name', label: 'First name' },
	{ code: 'company', label: 'Company' },
	{ code: 'rep_name', label: 'My name' }
] as const;

/** The two addresses a WhatsApp template can take, a rep's own templates included. */
export const CONTACT_CODES = [
	{ code: 'lead_email', label: 'Their email' },
	{ code: 'rep_email', label: 'My email' }
] as const;

/** The codes of an email, as names. */
export const EMAIL_CODE_NAMES: readonly string[] = FIELDS.map((f) => f.code);
/** The codes only a meeting reminder's WhatsApp template takes (the portal fills them). */
export const REMINDER_CODES = [
	{ code: 'meeting_at', label: 'Meeting day and time' },
	{ code: 'meeting_when', label: 'Meeting time in words' },
	{ code: 'meet_link', label: 'Meet link' }
] as const;

/** The codes of a WhatsApp template, as names. */
export const WHATSAPP_CODE_NAMES: readonly string[] = [...CODES, ...CONTACT_CODES, ...REMINDER_CODES].map((c) => c.code);

/** A code's plain name ("My name" for `rep_name`). */
export const CODE_LABEL = Object.fromEntries([...FIELDS, ...REMINDER_CODES, ...CONTACT_CODES].map((f) => [f.code, f.label])) as Record<Code, string>;

export function isCode(s: string, known: readonly string[] = EMAIL_CODE_NAMES): s is Code {
	return known.includes(s);
}

/** What an email or brochure insert chip writes: the names fall back to "there". */
export const INSERTS: readonly { label: string; code: string }[] = FIELDS.map((f) => ({
	label: f.label,
	code: f.code === 'first_name' || f.code === 'full_name' ? `{{${f.code}|there}}` : `{{${f.code}}}`
}));

/** A code as it is stored. */
export function codeText(code: string, fallback?: string): string {
	return fallback === undefined ? `{{${code}}}` : `{{${code}|${fallback}}}`;
}

/** A piece of a template's text: words, or one known code. */
export type Piece = { text: string } | { code: Code; fallback?: string };

/** The text cut into words and known codes (`{{code}}`, `{{code|fallback}}`, old `{code}`). An
 *  unknown code stays in the words, as written. */
export function pieces(text: string, known: readonly string[] = EMAIL_CODE_NAMES): Piece[] {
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
		if (isCode(code, known)) out.push(fallback === undefined ? { code } : { code, fallback });
		else words(m[0]);
		last = m.index + m[0].length;
	}
	words(text.slice(last));
	return out;
}

/** The text with every known code written the one way (`{{code}}`); old `{code}` included. */
export function normalizeCodes(text: string, known: readonly string[] = EMAIL_CODE_NAMES): string {
	return pieces(text, known)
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

export type Sample = Record<EmailCode, string>;

/** The sample person the preview shows: "Anita at Brightleaf Appliances", from the signed-in person. */
export function SAMPLE(repName: string): Sample {
	return {
		first_name: 'Anita',
		last_name: 'Rao',
		full_name: 'Anita Rao',
		designation: 'Head of Marketing',
		company: 'Brightleaf Appliances',
		company_website: 'brightleaf.example',
		location: 'Pune',
		status: 'Call back',
		follow_up_date: 'Fri 18 Dec',
		meeting_date: 'Mon 21 Dec',
		meeting_time: '3:00 pm',
		meeting_day: 'Monday, 21 December',
		meeting_when: 'on Monday, 21 December at 3:00 pm IST',
		meet_link: 'https://meet.google.com/abc-defg-hij',
		rep_name: repName,
		rep_job_title: 'Sales manager',
		rep_email: 'you@example.com',
		rep_phone: '+91 98765 43210'
	};
}

/** The template as the sample person would get it. A website that is a link's address gets its
 *  scheme, and no value becomes a link (its square brackets are changed), as the server does it. */
export function fillSample(text: string, vars: Sample): string {
	let out = '';
	for (const p of pieces(text)) {
		if ('text' in p) {
			out += p.text;
			continue;
		}
		const value = vars[p.code as EmailCode].trim();
		if (value === '') {
			out += p.fallback ?? '';
			continue;
		}
		const isAddress = out.trimEnd().endsWith('](');
		if (p.code === 'company_website' && isAddress && !value.includes(':') && value.includes('.')) out += 'https://';
		out += isAddress ? value.replace(/\[/g, '%5B').replace(/\]/g, '%5D') : value.replace(/\[/g, '(').replace(/\]/g, ')');
	}
	return out;
}

/** The codes of an email written `{{code}}` or `{{code|fallback}}`, read exactly as the server
 *  reads them (`{{`, then the first `}}`; the old single-brace form is WhatsApp's and not read).
 *  A code with `fallback: undefined` has none; an empty fallback (`{{last_name|}}`) is one. */
export function emailTokens(text: string): { code: string; fallback?: string }[] {
	const out: { code: string; fallback?: string }[] = [];
	let rest = text;
	for (;;) {
		const start = rest.indexOf('{{');
		if (start < 0) return out;
		const after = rest.slice(start + 2);
		const end = after.indexOf('}}');
		if (end < 0) return out;
		const inner = after.slice(0, end);
		const bar = inner.indexOf('|');
		out.push(bar < 0 ? { code: inner.trim() } : { code: inner.slice(0, bar).trim(), fallback: inner.slice(bar + 1).trim() });
		rest = after.slice(end + 2);
	}
}

/** The known codes a template uses without a fallback: a lead who has no value for one cannot be
 *  emailed with it. Plain names, each once, in the order they appear. */
export function codesWithoutFallback(...texts: string[]): { code: Code; label: string }[] {
	const seen: { code: Code; label: string }[] = [];
	for (const t of texts) {
		for (const tok of emailTokens(t)) {
			if (tok.fallback === undefined && isCode(tok.code) && !seen.some((s) => s.code === tok.code)) seen.push({ code: tok.code, label: CODE_LABEL[tok.code] });
		}
	}
	return seen;
}
