/** The WhatsApp settings section: the number's health line and the template editor's rules. */
import type { NumberHealth, WaTemplate } from './types';

/** One sentence on the number's quality (Meta's rating), for the sales lead. */
export function healthLine(h: NumberHealth): string {
	if (!h.rating) return 'The number has not been checked yet.';
	const when = h.checked_at ? ` Checked ${new Date(h.checked_at).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })}.` : '';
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

export const FIELD_LABEL: Record<string, string> = {
	first_name: 'First name',
	company: 'Company',
	rep_name: 'Rep name'
};

export const FIELDS = ['first_name', 'company', 'rep_name'] as const;

/** A blank template for the editor. */
export function blankTemplate(): WaTemplate {
	return { name: '', language: 'en', label: '', preview: '', params: [], param_names: [], active: true };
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
