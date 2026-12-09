import type { Counts, ImportView } from './types';

const number = new Intl.NumberFormat('en-US');

/** `1,240` */
export function n(value: number): string {
	return number.format(value);
}

/** "1,240 new, 86 already here, 31 without a number, 12 to review" */
export function countsSentence(c: Pick<Counts, 'new' | 'repeats' | 'no_number' | 'review'>): string {
	return [
		`${n(c.new)} new`,
		`${n(c.repeats)} already here`,
		`${n(c.no_number)} without a number`,
		`${n(c.review)} to review`
	].join(', ');
}

/** What a finished (or running) import did, for the progress page. */
export function resultLines(v: Pick<ImportView, 'created' | 'merged' | 'skipped_no_number' | 'skipped_other' | 'review_open'>): string[] {
	const out = [`${n(v.created)} added`, `${n(v.merged)} already here and updated`];
	if (v.skipped_no_number) out.push(`${n(v.skipped_no_number)} left out for having no number`);
	if (v.skipped_other) out.push(`${n(v.skipped_other)} left out`);
	if (v.review_open) out.push(`${n(v.review_open)} waiting for you`);
	return out;
}

/** How far a running import has got, 0 to 100. */
export function percent(done: number, total: number): number {
	if (total <= 0) return 100;
	return Math.min(100, Math.floor((done / total) * 100));
}

/** The confirmation before an undo. */
export function undoText(removable: number, kept: number): string {
	const people = (k: number) => (k === 1 ? '1 person' : `${n(k)} people`);
	const first = `Removes ${people(removable)} nobody has contacted.`;
	if (kept === 0) return first;
	return `${first} ${n(kept)} already contacted ${kept === 1 ? 'stays' : 'stay'}.`;
}
