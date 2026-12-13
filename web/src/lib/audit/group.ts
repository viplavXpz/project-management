/**
 * The audit's repeated rows, said once (report 12): a bulk action is logged once per lead, so
 * rows of the same person, the same action, the same minute (and the same receiver) are one line
 * with a count and "Show all". Also what each line says about its target and, where the entry
 * kept it, from what to what. Pure, so it is unit-tested.
 */
import type { AuditRowView } from './types';

export interface AuditGroup {
	/** Newest first, as the API gives them. */
	rows: AuditRowView[];
}

const data = (r: AuditRowView): Record<string, unknown> => (r.data ?? {}) as Record<string, unknown>;
const minute = (at: string): string => at.slice(0, 16);
const receiver = (r: AuditRowView): string => (typeof data(r).to === 'string' ? (data(r).to as string) : '');

/** Whether `b` continues the group that `a` started. */
function same(a: AuditRowView, b: AuditRowView): boolean {
	return (a.actor?.id ?? '') === (b.actor?.id ?? '') && a.action === b.action && minute(a.at) === minute(b.at) && receiver(a) === receiver(b) && !a.on_behalf && !b.on_behalf;
}

/** Consecutive rows that are alike become one group; any other row is a group of one. */
export function groupRows(rows: AuditRowView[]): AuditGroup[] {
	const out: AuditGroup[] = [];
	for (const r of rows) {
		const last = out.at(-1);
		if (last && same(last.rows[0], r)) last.rows.push(r);
		else out.push({ rows: [r] });
	}
	return out;
}

/** Only these say a count in their line; for the others a group is "(N entries)" after the label. */
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The line for a group: what happened, to what, and how many. `names` maps a user id to a name. */
export function groupLabel(label: string, g: AuditGroup, names: Map<string, string>): string {
	const first = g.rows[0];
	const n = g.rows.length;
	const d = data(first);
	if (first.action === 'sales.owner_changed') {
		const to = typeof d.to === 'string' ? names.get(d.to) : undefined;
		// A company's move says how many people moved with it.
		const leads = g.rows.reduce((sum, r) => sum + (typeof data(r).people === 'number' ? (data(r).people as number) : 1), 0);
		return `Moved ${plural(leads, 'sales lead', 'sales leads')} to ${to ?? 'another rep'}`;
	}
	if (first.action === 'sales.calling_user_changed' && first.target_id) {
		const who = names.get(first.target_id);
		if (who) return n > 1 ? `Changed calling setup for ${who}` : `Changed calling setup for ${who}`;
	}
	return label;
}

/** "from, to" for a setting that kept what it was before, or null. Only the AI helper keeps it so far. */
export function changeWords(r: AuditRowView): string | null {
	if (r.action !== 'assistant.settings_changed') return null;
	const d = data(r);
	const before = d.before as { enabled?: boolean; daily_messages?: number; monthly_tokens?: number } | undefined;
	if (!before) return null;
	const parts: string[] = [];
	if (typeof d.enabled === 'boolean' && before.enabled !== d.enabled) parts.push(`switched ${d.enabled ? 'on' : 'off'}`);
	if (typeof d.daily_messages === 'number' && before.daily_messages !== d.daily_messages) {
		parts.push(`messages a day from ${before.daily_messages} to ${d.daily_messages}`);
	}
	if (typeof d.monthly_tokens === 'number' && before.monthly_tokens !== d.monthly_tokens) {
		parts.push(`monthly allowance from ${Number(before.monthly_tokens).toLocaleString('en-GB')} to ${d.monthly_tokens.toLocaleString('en-GB')} tokens`);
	}
	return parts.length ? parts.join('; ') : 'nothing changed';
}

/** The text a search looks in: the line, the person, the project, the note. */
export function searchText(label: string, r: AuditRowView): string {
	const d = data(r);
	return [label, r.actor?.name ?? 'System', r.project?.name ?? '', typeof d.note === 'string' ? d.note : '', r.action].join(' ').toLowerCase();
}
