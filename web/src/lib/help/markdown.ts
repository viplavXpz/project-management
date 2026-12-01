/**
 * A small reader for the operations documents the portal shows (Plan 8 H4): headings, paragraphs,
 * bullet and numbered lists, with **bold** and `code` inside. It returns plain data that the page
 * renders as text nodes, so nothing in a document can become HTML.
 */

export type Span = { kind: 'text' | 'strong' | 'code'; text: string };
export type Block =
	| { kind: 'heading'; level: 1 | 2 | 3; spans: Span[] }
	| { kind: 'paragraph'; spans: Span[] }
	| { kind: 'list'; ordered: boolean; items: Span[][] };

/** `**bold**` and `` `code` `` inside one line or paragraph. */
export function spans(text: string): Span[] {
	const out: Span[] = [];
	const re = /\*\*([^*]+)\*\*|`([^`]+)`/g;
	let last = 0;
	for (const m of text.matchAll(re)) {
		const at = m.index ?? 0;
		if (at > last) out.push({ kind: 'text', text: text.slice(last, at) });
		out.push(m[1] !== undefined ? { kind: 'strong', text: m[1] } : { kind: 'code', text: m[2] });
		last = at + m[0].length;
	}
	if (last < text.length) out.push({ kind: 'text', text: text.slice(last) });
	return out;
}

export function parse(source: string): Block[] {
	const blocks: Block[] = [];
	let para: string[] = [];
	let list: { ordered: boolean; items: string[] } | null = null;
	const flush = () => {
		if (para.length) blocks.push({ kind: 'paragraph', spans: spans(para.join(' ')) });
		para = [];
		if (list) blocks.push({ kind: 'list', ordered: list.ordered, items: list.items.map(spans) });
		list = null;
	};
	for (const raw of source.replace(/\r\n?/g, '\n').split('\n')) {
		const line = raw.trimEnd();
		const heading = /^(#{1,3})\s+(.*)$/.exec(line);
		const bullet = /^[-*]\s+(.*)$/.exec(line);
		const numbered = /^\d+\.\s+(.*)$/.exec(line);
		if (line.trim() === '') {
			flush();
		} else if (heading) {
			flush();
			const level = heading[1].length as 1 | 2 | 3;
			blocks.push({ kind: 'heading', level, spans: spans(heading[2]) });
		} else if (bullet || numbered) {
			const ordered = !!numbered;
			if (para.length || (list && list.ordered !== ordered)) flush();
			list ??= { ordered, items: [] };
			list.items.push((bullet ?? numbered)![1]);
		} else if (list && /^\s+\S/.test(raw)) {
			// A continuation line of the last list item.
			list.items[list.items.length - 1] += ' ' + line.trim();
		} else {
			if (list) flush();
			para.push(line.trim());
		}
	}
	flush();
	return blocks;
}
