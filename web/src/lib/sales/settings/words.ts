/** The words of Settings > Sales that say what a setting does (screen review 11). Pure, so the unit tests run it. */

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What the retry rule adds up to: "A lead gets 5 tries, 2 working days apart, so the last try is 8 working days after the first." */
export function retryConsequence(tries: number, gap: number): string {
	if (!Number.isInteger(tries) || !Number.isInteger(gap) || tries < 1 || gap < 1) return '';
	const head = `A lead gets ${plural(tries, 'try', 'tries')}, ${gap === 1 ? 'a working day' : `${gap} working days`} apart`;
	if (tries === 1) return `${head}. It moves on after the first unanswered call.`;
	return `${head}, so the last try is ${plural((tries - 1) * gap, 'working day', 'working days')} after the first.`;
}

/** The incoming-call chain as one sentence. The "owner" is the rep the caller's lead belongs to. */
export function ringChain(ownerSeconds: number, otherSeconds: number, others: number): string {
	const first = `A call first rings the browser of the rep who owns the lead for ${plural(ownerSeconds, 'second', 'seconds')}`;
	const rest = others > 0 ? `, then up to ${plural(others, 'other ready rep', 'other ready reps')} for ${plural(otherSeconds, 'second', 'seconds')} each` : '';
	return `${first}${rest}, then that rep's mobile for missed calls, if one is set.`;
}

/** The warning when recordings are kept for a shorter time than they are now. */
export function retentionWarning(before: number, now: number): string {
	if (!Number.isFinite(now) || now >= before) return '';
	return `Saving will delete recordings older than ${plural(now, 'month', 'months')} for good.`;
}

/** Splits a countries box ("+91, 44") into codes with their `+`. */
export function parseCountryCodes(text: string): string[] {
	return text
		.split(/[,\s]+/)
		.map((c) => c.trim())
		.filter((c) => c !== '')
		.map((c) => (c.startsWith('+') ? c : `+${c}`));
}

/** A few calling codes by name, so a chip reads "India +91". Others show the code alone. */
const COUNTRY_NAMES: Record<string, string> = {
	'+91': 'India',
	'+44': 'United Kingdom',
	'+1': 'US and Canada',
	'+971': 'United Arab Emirates',
	'+65': 'Singapore',
	'+61': 'Australia',
	'+49': 'Germany',
	'+33': 'France'
};
export function countryChip(code: string): string {
	return COUNTRY_NAMES[code] ? `${COUNTRY_NAMES[code]} ${code}` : code;
}

/** A number outside its range, in words ("Use 1 to 10."); '' when it is fine. */
export function rangeProblem(value: unknown, min: number, max: number): string {
	const n = Number(value);
	if (value === '' || value === null || value === undefined || !Number.isInteger(n) || n < min || n > max) return `Use ${min} to ${max}.`;
	return '';
}

/** One line under the board rules: how many reps the current numbers would flag, or '' when unknown. */
export function flagPreview(flagged: number, reps: number): string {
	if (reps <= 0) return '';
	return `Right now the saved rules flag ${flagged} of ${plural(reps, 'rep', 'reps')}.`;
}
