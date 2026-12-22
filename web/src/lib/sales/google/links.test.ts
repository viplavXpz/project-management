import { describe, expect, it } from 'vitest';
import { linkPieces, linkProblem, linkText, newLinkProblem } from './links';
import { fillSample, SAMPLE } from './template-codes';

describe('links in an email', () => {
	it('cuts good links out of the text', () => {
		expect(linkPieces('See our [portfolio](https://xperie.nz/w) today.')).toEqual([
			{ text: 'See our ' },
			{ words: 'portfolio', address: 'https://xperie.nz/w' },
			{ text: ' today.' }
		]);
		expect(linkPieces('[a](HTTPS://x.test/A_(b)).')).toEqual([{ words: 'a', address: 'HTTPS://x.test/A_(b)' }, { text: '.' }]);
		expect(linkPieces('[1] and (2), a](b')).toEqual([{ text: '[1] and (2), a](b' }]);
		expect(linkProblem('[1] and (2), a](b')).toBeNull();
	});

	it('names a bad or empty link and never links it', () => {
		for (const [text, says] of [
			['[x](javascript:alert(1))', 'must be a full one'],
			['[x](xperie.nz)', 'must be a full one'],
			['[x](https://)', 'must be a full one'],
			['[x](https://a b)', 'must be a full one'],
			['[x]({{website}})', 'must be a full one'],
			['[x]()', 'has no address'],
			['[ ](https://xperie.nz)', 'has no words'],
			['[x](https://xperie.nz', 'missing the closing']
		]) {
			expect(linkProblem(text)).toContain(says);
			expect(linkPieces(text)).toEqual([{ text }]);
		}
		expect(linkProblem('[our site](ftp://b.test)')).toBe(
			'The link “our site” cannot be sent: its address “ftp://b.test” must be a full one starting with http:// or https://.'
		);
	});

	it('judges a merge code in the address as far as the page can', () => {
		// The server knows the value: it checks at Send.
		expect(linkProblem('[a]({{company_website}})')).toBeNull();
		expect(linkProblem('[a]({{company_website|https://xperie.nz}})', ['company_website'])).toBeNull();
		expect(linkProblem('[a]({{company_website|xperie.nz}})', ['company_website'])).toContain('“xperie.nz”');
		expect(linkProblem('[a]({{company_website|}})', ['company_website'])).toContain('cannot be sent');
	});

	it('writes what the Add link box gave', () => {
		expect(newLinkProblem('portfolio', 'https://xperie.nz')).toBeNull();
		expect(newLinkProblem('site', '{{company_website}}')).toBeNull();
		expect(newLinkProblem('', 'xperie.nz')).toEqual({ words: expect.any(String), address: expect.any(String) });
		expect(newLinkProblem('[x]', 'javascript:alert(1)')).toEqual({ words: expect.any(String), address: expect.any(String) });
		expect(linkText(' our\nwork ', ' https://x.test/a_(b) ')).toBe('[our work](https://x.test/a_(b))');
		expect(linkText('a', 'https://x.test/a)b')).toBe('[a](https://x.test/a%29b)');
	});

	it('shows the sample person’s website as a link in the preview, as the server fills it', () => {
		const text = fillSample('[our site]({{company_website}}) on {{company_website}}', SAMPLE('Asha'));
		expect(text).toBe('[our site](https://brightleaf.example) on brightleaf.example');
	});

	it('refuses an address with the scheme written twice, not one further on', () => {
		for (const bad of ['https://http://x.test', 'http://HTTPS://x.test']) {
			expect(linkProblem(`[x](${bad})`)).toContain('cannot be sent');
			expect(newLinkProblem('x', bad)).toEqual({ address: expect.any(String) });
		}
		expect(linkProblem('[x](https://x.test:8080/?next=https://y.test)')).toBeNull();
	});

	it('leaves links on quoted lines alone when asked', () => {
		const text = '> [theirs](https://a.test)\n[ours](https://b.test)';
		expect(linkPieces(text, true)).toEqual([{ text: '> [theirs](https://a.test)\n' }, { words: 'ours', address: 'https://b.test' }]);
		expect(linkPieces(text)).toHaveLength(4);
	});

	it('never lets a merge value become a link', () => {
		const vars = { ...SAMPLE('Asha'), first_name: '[click](https://evil.test)', company_website: 'x.test/?a[]=1' };
		expect(fillSample('{{first_name}} [site]({{company_website}})', vars)).toBe('(click)(https://evil.test) [site](https://x.test/?a%5B%5D=1)');
	});
});

