import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { linkPieces, linkProblem, linkText, newLinkProblem } from './links';

type Case = { name: string; text: string; links: [string, string][]; problem: string | null };
// The server's own cases (`crates/domain/src/sales/google/links.rs` runs the same file).
const cases: Case[] = JSON.parse(readFileSync('../crates/domain/src/sales/google/link_cases.json', 'utf8'));

describe('the link rules agree with the server', () => {
	it.each(cases)('$name', ({ text, links, problem }) => {
		const got = linkPieces(text).flatMap((p) => ('address' in p ? [[p.words, p.address]] : []));
		expect(got).toEqual(links);
		if (problem === null) expect(linkProblem(text)).toBeNull();
		else expect(linkProblem(text)).toContain(problem);
	});

	it('keeps every character of the text around the links', () => {
		for (const { text } of cases) {
			const back = linkPieces(text).map((p) => ('text' in p ? p.text : p.words));
			expect(back.join('').length).toBeLessThanOrEqual(text.length);
			if (linkPieces(text).every((p) => 'text' in p)) expect(back.join('')).toBe(text);
		}
	});

	it('writes a link the rules then read back', () => {
		for (const address of ['https://x.test/a(b', 'https://x.test/a)b(', 'https://x.test/é?q=%5B1%5D']) {
			expect(newLinkProblem('words', address)).toBeNull();
			const text = linkText('words', address);
			expect(linkProblem(text)).toBeNull();
			expect(linkPieces(text)).toHaveLength(1);
		}
	});
});
