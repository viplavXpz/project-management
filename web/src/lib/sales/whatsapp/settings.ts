/** The WhatsApp settings section: the number's health line and the template editor's rules. */
import { dayAt } from '$lib/format';
import { templateMarketLabel } from '../market';
import { CODE_LABEL, CODES, CONTACT_CODES, REMINDER_CODES } from '../google/template-codes';
import type { NumberHealth, WaTemplate } from './types';

/** One sentence on the number's quality (Meta's rating), for the sales lead. */
export function healthLine(h: NumberHealth): string {
	if (!h.rating) return 'The number has not been checked yet.';
	const when = h.checked_at ? ` Checked ${dayAt(h.checked_at)}.` : '';
	switch (h.rating) {
		case 'GREEN':
			return `The number's quality is good.${when}`;
		case 'YELLOW':
			return `The number's quality has dropped to medium. Meta may soon limit our messages.${when}`;
		case 'RED':
			return `The number's quality is low. Meta may limit our messages, which also slows sign-in codes.${when}`;
		default:
			return `The number's rating is ${h.rating.toLowerCase()}.${when}`;
	}
}

/** Whether to show the line as a warning (anything but good). */
export function healthWarns(h: NumberHealth): boolean {
	return h.rating === 'YELLOW' || h.rating === 'RED';
}

/** The same plain names as the email templates' chips (UI review 2.3: "My name", not "Rep name"). */
export const FIELD_LABEL: Record<string, string> = CODE_LABEL;

export const FIELDS = [...CODES, ...CONTACT_CODES, ...REMINDER_CODES].map((c) => c.code);

/** A meeting reminder's template: it takes the meeting's time or link, so the portal sends it and
 *  reps do not. */
export function isReminderTemplate(t: Pick<WaTemplate, 'params'>): boolean {
	return t.params.some((p) => REMINDER_CODES.some((c) => c.code === p));
}

/** A blank template for the editor. */
export function blankTemplate(): WaTemplate {
	return { name: '', language: 'en', label: '', preview: '', params: [], param_names: [], active: true, market: 'both' };
}

/** What is wrong with a template in the editor (the server checks again), or null. */
export function templateProblem(t: WaTemplate, all: WaTemplate[]): string | null {
	if (!/^[a-z0-9_]{1,255}$/.test(t.name)) return 'Use the exact name from WhatsApp: lower-case letters, digits and underscores.';
	if (!/^[A-Za-z_]{2,8}$/.test(t.language)) return 'Use the language code from WhatsApp, such as en.';
	if (!t.label.trim()) return 'Give it a name your team will recognise.';
	if (all.filter((x) => x.name === t.name).length > 1) return 'Another template has this name.';
	if (t.param_names.length > 0 && t.param_names.length !== t.params.length) return 'Give a Meta name for every field, or for none.';
	if (t.param_names.some((n) => !/^[a-z0-9_]{1,100}$/.test(n))) return 'Meta names use lower-case letters, digits and underscores.';
	return null;
}

const LANGUAGES: { value: string; label: string }[] = [
	{ value: 'en', label: 'English' },
	{ value: 'en_US', label: 'English (US)' },
	{ value: 'en_GB', label: 'English (UK)' },
	{ value: 'hi', label: 'Hindi' },
	{ value: 'bn', label: 'Bengali' },
	{ value: 'gu', label: 'Gujarati' },
	{ value: 'kn', label: 'Kannada' },
	{ value: 'ml', label: 'Malayalam' },
	{ value: 'mr', label: 'Marathi' },
	{ value: 'pa', label: 'Punjabi' },
	{ value: 'ta', label: 'Tamil' },
	{ value: 'te', label: 'Telugu' },
	{ value: 'ur', label: 'Urdu' },
	{ value: 'ar', label: 'Arabic' },
	{ value: 'fr', label: 'French' },
	{ value: 'de', label: 'German' },
	{ value: 'es', label: 'Spanish' },
	{ value: 'pt_BR', label: 'Portuguese (Brazil)' }
];

/** A language by its name ("Hindi" for `hi`); a code that is not in the list stays as it is. */
export function languageName(code: string): string {
	return LANGUAGES.find((l) => l.value === code)?.label ?? code;
}

/** The languages to choose from, by name; a code the list does not know is kept at the end, so a
 *  template saved with it is never silently changed. */
export function languageOptions(current: string): { value: string; label: string }[] {
	return LANGUAGES.some((l) => l.value === current) || !current ? LANGUAGES : [...LANGUAGES, { value: current, label: current }];
}

/** What a template's row says under its name: the language, and the fields it fills. */
export function rowDetail(t: Pick<WaTemplate, 'language' | 'params' | 'market'>): string {
	const market = t.market && t.market !== 'both' ? templateMarketLabel(t.market) : '';
	const fields = t.params.map((p) => (FIELD_LABEL[p] ?? p).toLowerCase());
	return [market, languageName(t.language), fields.length ? `fills ${fields.join(', ')}` : ''].filter(Boolean).join(' · ');
}

/** The first line of what a template says. */
export function firstLine(preview: string): string {
	return preview.split('\n').find((l) => l.trim() !== '')?.trim() ?? '';
}

/** The first line of what a template says, for the list (cut at 90 characters). */
export function previewLine(preview: string): string {
	const first = firstLine(preview);
	return first.length > 90 ? `${first.slice(0, 89)}…` : first;
}

/** What to do when the number's quality is not good; '' when it is fine or not known. */
export function healthAdvice(h: NumberHealth): string {
	if (h.rating === 'YELLOW') return 'Send fewer first messages and only to people who expect them, until it recovers.';
	if (h.rating === 'RED') return 'Stop sending first messages for now and ask the person who runs the WhatsApp account to look at it.';
	return '';
}
