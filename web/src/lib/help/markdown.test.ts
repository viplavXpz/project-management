import { describe, expect, it } from 'vitest';
import { parse, spans } from './markdown';

describe('help markdown', () => {
	it('reads headings, paragraphs and both kinds of list', () => {
		const blocks = parse(
			'# Title\n\nOne line\nand the next.\n\n## Steps\n\n1. First\n   continued\n2. Second\n\n- a\n- b\n'
		);
		expect(blocks).toEqual([
			{ kind: 'heading', level: 1, spans: [{ kind: 'text', text: 'Title' }] },
			{ kind: 'paragraph', spans: [{ kind: 'text', text: 'One line and the next.' }] },
			{ kind: 'heading', level: 2, spans: [{ kind: 'text', text: 'Steps' }] },
			{
				kind: 'list',
				ordered: true,
				items: [[{ kind: 'text', text: 'First continued' }], [{ kind: 'text', text: 'Second' }]]
			},
			{
				kind: 'list',
				ordered: false,
				items: [[{ kind: 'text', text: 'a' }], [{ kind: 'text', text: 'b' }]]
			}
		]);
	});

	it('marks bold and code, and keeps markup as plain text', () => {
		expect(spans('Choose **Reopen** in `review` <script>x</script>')).toEqual([
			{ kind: 'text', text: 'Choose ' },
			{ kind: 'strong', text: 'Reopen' },
			{ kind: 'text', text: ' in ' },
			{ kind: 'code', text: 'review' },
			{ kind: 'text', text: ' <script>x</script>' }
		]);
	});

	it('reads the correction-path document', async () => {
		const { readFileSync } = await import('node:fs');
		const doc = readFileSync(
			new URL('../../../../docs/operations/correcting-recorded-decisions.md', import.meta.url),
			'utf8'
		);
		const blocks = parse(doc);
		expect(blocks[0]).toMatchObject({ kind: 'heading', level: 1 });
		expect(blocks.some((b) => b.kind === 'heading' && b.spans[0].text === 'What you cannot do')).toBe(
			true
		);
		// QA-3: the portal shows this document; it names no other file the reader cannot open.
		expect(doc).not.toMatch(/[\w-]+\.md\b/);
	});
});
