/**
 * Test support (never imported by the app): reads the HTML that `svelte/server`'s `render` gives
 * a component, so a unit test can check what a screen reader would meet (roles, names, order)
 * without a browser. The input is the compiler's own well-formed output, not arbitrary HTML.
 */

export interface El {
	tag: string;
	attrs: Record<string, string>;
	children: Node[];
	parent: El | null;
}
export type Node = El | string;

const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr']);

const decode = (s: string) =>
	s
		.replace(/&quot;/g, '"')
		.replace(/&#39;/g, "'")
		.replace(/&lt;/g, '<')
		.replace(/&gt;/g, '>')
		.replace(/&amp;/g, '&');

/** The tree of `html` under a root element named `#root`. */
export function parse(html: string): El {
	const root: El = { tag: '#root', attrs: {}, children: [], parent: null };
	let at = root;
	const re = /<!--[\s\S]*?-->|<\/([a-zA-Z][\w-]*)\s*>|<([a-zA-Z][\w-]*)((?:\s+[^\s=/>]+(?:="[^"]*")?)*)\s*(\/?)>|([^<]+)/g;
	for (const m of html.matchAll(re)) {
		const [, close, open, attrText, selfClose, text] = m;
		if (text !== undefined) {
			at.children.push(decode(text));
		} else if (close) {
			// Close up to the matching element (the compiler's output always matches).
			let e: El | null = at;
			while (e && e.tag !== close.toLowerCase()) e = e.parent;
			if (e?.parent) at = e.parent;
		} else if (open) {
			const attrs: Record<string, string> = {};
			for (const a of (attrText ?? '').matchAll(/([^\s=/>]+)(?:="([^"]*)")?/g)) attrs[a[1]] = decode(a[2] ?? '');
			const el: El = { tag: open.toLowerCase(), attrs, children: [], parent: at };
			at.children.push(el);
			if (!selfClose && !VOID.has(el.tag)) at = el;
		}
	}
	return root;
}

/** Every element under `root` (document order) that `pick` accepts. */
export function all(root: El, pick: (e: El) => boolean): El[] {
	const out: El[] = [];
	const walk = (e: El) => {
		for (const c of e.children) {
			if (typeof c === 'string') continue;
			if (pick(c)) out.push(c);
			walk(c);
		}
	};
	walk(root);
	return out;
}

export const hasClass = (e: El, name: string) => (e.attrs.class ?? '').split(/\s+/).includes(name);

/** The element's role: its `role`, else the one its tag implies (only the tags these tests meet). */
export function role(e: El): string | null {
	if (e.attrs.role) return e.attrs.role;
	if (e.tag === 'nav') return 'navigation';
	if (e.tag === 'a' && 'href' in e.attrs) return 'link';
	if (e.tag === 'button') return 'button';
	if (/^h[1-6]$/.test(e.tag)) return 'heading';
	return null;
}

/** The text inside, less what is hidden from assistive technology (`aria-hidden`). */
export function text(n: Node): string {
	if (typeof n === 'string') return n;
	if (n.attrs['aria-hidden'] === 'true') return '';
	return n.children.map(text).join('');
}

/** All the text inside, what is hidden from assistive technology included (what the eye sees). */
export function shown(n: Node): string {
	return typeof n === 'string' ? n : n.children.map(shown).join('');
}

const squash = (s: string) => s.replace(/\s+/g, ' ').trim();

/** The accessible name, as far as these components need: `aria-label`, `aria-labelledby`, else the text. */
export function name(e: El, root?: El): string {
	if (e.attrs['aria-label'] !== undefined) return squash(e.attrs['aria-label']);
	const by = e.attrs['aria-labelledby'];
	if (by && root) {
		const ids = by.split(/\s+/);
		return squash(ids.map((id) => all(root, (x) => x.attrs.id === id).map(text).join(' ')).join(' '));
	}
	return squash(text(e));
}

/** Elements with this role (and name, when given). */
export function byRole(root: El, r: string, n?: string | RegExp): El[] {
	return all(root, (e) => role(e) === r && (n === undefined || (typeof n === 'string' ? name(e, root) === n : n.test(name(e, root)))));
}

/** Whether `a` comes before `b` in the document. */
export function before(root: El, a: El, b: El): boolean {
	const order = all(root, () => true);
	return order.indexOf(a) >= 0 && order.indexOf(a) < order.indexOf(b);
}
