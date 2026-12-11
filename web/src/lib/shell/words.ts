/** The shell's small words, kept pure so the unit tests read them. */
import type { CountView } from './counts.svelte';

/** "Asha Rao" → "AR" (first and last word), as the top bar's account button. */
export function initials(person: string): string {
	return person
		.trim()
		.split(/\s+/)
		.filter((_, i, all) => i === 0 || i === all.length - 1)
		.map((w) => [...w][0] ?? '')
		.join('')
		.toUpperCase();
}

/** Settings' mark for the Admin (the health dot of today's account menu, `adminMenuLabel`):
 *  "Settings, 2 problems", the number as its chip. None without problems. */
export function settingsLabel(problems: number): { view: CountView | null } {
	if (!problems || problems <= 0) return { view: null };
	return { view: { chip: String(problems), words: `${problems} ${problems === 1 ? 'problem' : 'problems'}`, accent: false } };
}
