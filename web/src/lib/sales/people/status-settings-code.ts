/** The code of a status (Part 2): 1 to 12 of A to Z, 0 to 9 and `_`, unique in the studio. A new
 *  status gets a suggestion from its name; it can always be typed over. Pure. */
const RULE = /^[A-Z0-9_]{1,12}$/;

export const isValidCode = (code: string): boolean => RULE.test(code);

/** Initials of the words, at most four ("Hot prospect" -> HP); one word gives its first
 *  letters. If taken (any case), a digit is added: HP2, HP3 ... */
export function suggestCode(name: string, taken: string[]): string {
	const words = name
		.toUpperCase()
		.split(/[^A-Z0-9]+/)
		.filter((w) => w !== '');
	if (words.length === 0) return '';
	const base = (words.length === 1 ? words[0].slice(0, 4) : words.map((w) => w[0]).join('').slice(0, 4));
	const used = new Set(taken.map((t) => t.toUpperCase()));
	if (!used.has(base)) return base;
	for (let n = 2; ; n++) {
		const next = `${base}${n}`;
		if (!used.has(next)) return next;
	}
}

/** Why this code cannot be used, or null. `others` are the other statuses' codes. */
export function codeProblem(code: string, others: string[]): string | null {
	if (code === '') return 'Give the status a code.';
	if (!isValidCode(code)) return 'Use 1 to 12 of A to Z, 0 to 9 and _.';
	if (others.some((o) => o.toUpperCase() === code)) return 'Another status already has that code.';
	return null;
}
