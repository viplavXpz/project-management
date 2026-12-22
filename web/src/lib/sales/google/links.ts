/**
 * Links in an email's message: `[words](https://address)`. Mirrors the server
 * (`domain::sales::google::links`), with the same sentences: only `http` and `https`, and a link
 * with no words or no full address stops the send. Pure, so the unit tests run it.
 */
import { EMAIL_CODE_NAMES as emailCodes, emailTokens } from './template-codes';

export type LinkPiece = { text: string } | { words: string; address: string };

/** `http://` or `https://`, something after it, no spaces. */
export function isWebAddress(address: string): boolean {
	// Not a second scheme straight after the first (`https://http://x`): the "host" ends in a colon.
	return /^https?:\/\/(?![/?#])(?![^/?#\s]*:(?:[/?#]|$))\S+$/i.test(address) && !/\p{Cc}/u.test(address);
}

/** Something written as a link, good or not (`address` is null without the closing bracket). */
type Found = { start: number; end: number; words: string; address: string | null };

function find(text: string): Found[] {
	const out: Found[] = [];
	let from = 0;
	for (;;) {
		const close = text.indexOf('](', from);
		if (close < 0) return out;
		const after = close + 2;
		const start = text.lastIndexOf('[', close);
		if (start < from || /[\]\n]/.test(text.slice(start + 1, close))) {
			from = after;
			continue;
		}
		let depth = 0;
		let end = -1;
		for (let j = after; j < text.length && text[j] !== '\n'; j++) {
			if (text[j] === '(') depth++;
			else if (text[j] === ')') {
				if (depth === 0) {
					end = j;
					break;
				}
				depth--;
			}
		}
		const words = text.slice(start + 1, close);
		if (end < 0) {
			out.push({ start, end: after, words, address: null });
			from = after;
		} else {
			out.push({ start, end: end + 1, words, address: text.slice(after, end).trim() });
			from = end + 1;
		}
	}
}

/** The text cut into words and good links; a link that is not good stays as written. With
 *  `skipQuoted`, so does one on a quoted line (`>`), which someone else wrote. */
export function linkPieces(text: string, skipQuoted = false): LinkPiece[] {
	const out: LinkPiece[] = [];
	let last = 0;
	for (const f of find(text)) {
		const words = f.words.trim();
		if (!words || f.address === null || !isWebAddress(f.address)) continue;
		if (skipQuoted && text[text.lastIndexOf('\n', f.start) + 1] === '>') continue;
		if (f.start > last) out.push({ text: text.slice(last, f.start) });
		out.push({ words, address: f.address });
		last = f.end;
	}
	if (last < text.length) out.push({ text: text.slice(last) });
	return out;
}

/** An address with merge codes, as far as the page can know it: an empty code takes its
 *  fallback. `null` when a code has a value only the server knows (it checks at Send). */
function knownAddress(address: string, emptyCodes: readonly string[]): string | null {
	const tokens = emailTokens(address);
	if (tokens.length === 0) return address;
	let out = address;
	for (const t of tokens) {
		// An unknown code stays as written, so it is judged as written.
		if (!emailCodes.includes(t.code)) continue;
		if (!emptyCodes.includes(t.code) || t.fallback === undefined) return null;
		out = out.replace(/\{\{[^{}]*\}\}/, t.fallback);
	}
	return out.trim();
}

/** The sentence for the first link that must stop the send, or null. `emptyCodes`: the merge
 *  codes with no value for this person. */
export function linkProblem(text: string, emptyCodes: readonly string[] = []): string | null {
	for (const f of find(text)) {
		const words = f.words.trim();
		const named = words ? `The link “${words}”` : 'A link';
		if (f.address === null) return `${named} is missing the closing “)” after its address.`;
		if (!words) return 'A link has no words. Write them between the square brackets, or remove the link.';
		if (!f.address) return `${named} has no address. Add one starting with https://, or remove the link.`;
		const address = knownAddress(f.address, emptyCodes);
		if (address !== null && !isWebAddress(address)) return badAddress(named, address);
	}
	return null;
}

function badAddress(named: string, address: string): string {
	return `${named} cannot be sent: its address “${address}” must be a full one starting with http:// or https://.`;
}

/** What the "Add link" box will not take, or null. A merge code may stand for the address. */
export function newLinkProblem(words: string, address: string): { words?: string; address?: string } | null {
	const w = words.trim();
	const a = address.trim();
	const out: { words?: string; address?: string } = {};
	if (!w) out.words = 'Write the words to click.';
	else if (/[[\]]/.test(w)) out.words = 'Leave out square brackets.';
	const startsWithCode = a.startsWith('{{') && emailTokens(a).length > 0;
	if (!a) out.address = 'Add the address.';
	else if (!startsWithCode && !isWebAddress(a)) out.address = 'Use a full address starting with http:// or https://, with no spaces.';
	return out.words || out.address ? out : null;
}

/** The link as it is written in a message. A lone bracket in the address is encoded, so it does
 *  not end the link early. */
export function linkText(words: string, address: string): string {
	let a = address.trim();
	let depth = 0;
	for (const c of a) {
		if (c === '(') depth++;
		else if (c === ')' && --depth < 0) break;
	}
	if (depth !== 0) a = a.replace(/\(/g, '%28').replace(/\)/g, '%29');
	return `[${words.replace(/\s+/g, ' ').trim()}](${a})`;
}
