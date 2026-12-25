import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { findSpot, type Spot } from './focus-return';

/** Just enough of an element for `findSpot` (the tests run in Node, with no DOM). */
class El {
	children: El[] = [];
	parent: El | null = null;
	attrs: Record<string, string> = {};
	connected = true;
	constructor(
		public tag: string,
		public text = ''
	) {}
	get tagName() {
		return this.tag.toUpperCase();
	}
	get id() {
		return this.attrs.id ?? '';
	}
	get textContent(): string {
		return this.text + this.children.map((c) => c.textContent).join('');
	}
	get isConnected(): boolean {
		return this.connected && (this.parent ? this.parent.isConnected : true);
	}
	getAttribute(name: string) {
		return this.attrs[name] ?? null;
	}
	getClientRects() {
		return [{}];
	}
	add(...kids: El[]) {
		for (const k of kids) {
			k.parent = this;
			this.children.push(k);
		}
		return this;
	}
	contains(other: El | null): boolean {
		for (let e = other; e; e = e.parent) if (e === this) return true;
		return false;
	}
	all(): El[] {
		return this.children.flatMap((c) => [c, ...c.all()]);
	}
	/** The selectors `findSpot` uses: its rows, its focusable controls, `tag` and `tag[data-testid="x"]`. */
	querySelectorAll(sel: string): El[] {
		if (sel.startsWith(':scope')) return this.children.filter((c) => c.tag === 'li' || c.tag === 'tr');
		if (sel.startsWith('a[href]')) return this.all().filter((e) => e.tag === 'button' || e.tag === 'a');
		const m = /^(\w+)(?:\[data-testid="([^"]+)"\])?$/.exec(sel);
		if (!m) throw new Error(`selector not faked: ${sel}`);
		return this.all().filter((e) => e.tag === m[1] && (!m[2] || e.attrs['data-testid'] === m[2]));
	}
	querySelector(sel: string): El | null {
		const m = /^\[aria-label="([^"]+)"\]$/.exec(sel);
		return m ? (this.all().find((e) => e.attrs['aria-label'] === m[1]) ?? null) : null;
	}
	getElementById(id: string): El | null {
		return this.all().find((e) => e.id === id) ?? null;
	}
}

const g = globalThis as unknown as { HTMLElement?: unknown; CSS?: unknown };
const before = { HTMLElement: g.HTMLElement, CSS: g.CSS };
beforeAll(() => {
	g.HTMLElement = El;
	g.CSS = { escape: (s: string) => s };
});
afterAll(() => {
	g.HTMLElement = before.HTMLElement;
	g.CSS = before.CSS;
});

const button = (name: string) => new El('button', name);
/** A page with a list of rows, each with an "Assign, Lumen Park" button and an "Open" one. */
function page(rows = 3) {
	const doc = new El('body');
	const other = button('Assign, Lumen Park');
	const list = new El('ul');
	list.attrs['aria-label'] = 'Needs you';
	for (let i = 0; i < rows; i++) list.add(new El('li').add(button('Open'), button('Assign, Lumen Park')));
	doc.add(new El('header').add(other), list);
	return { doc, list, other };
}
const spotAt = (list: El, index: number): Spot => ({
	id: '',
	tag: 'button',
	testid: null,
	name: 'Assign, Lumen Park',
	list: { el: list as unknown as Element, key: '[aria-label="Needs you"]' },
	index
});
const find = (spot: Spot, doc: El) => findSpot(spot, null, doc as unknown as Document) as unknown as El | null;

describe('findSpot', () => {
	it('takes the button of the same name in the opener’s own row, not the first in the page', () => {
		const { doc, list } = page();
		expect(find(spotAt(list, 2), doc)).toBe(list.children[2].children[1]);
	});

	it('takes the one nearest its old place when its row has moved', () => {
		const { doc, list } = page();
		// Row 1 lost its Assign: the nearest Assign to place 1 is row 0's or row 2's, never the header's.
		list.children[1].children.splice(1, 1);
		const got = find(spotAt(list, 1), doc);
		expect(got === list.children[0].children[1] || got === list.children[2].children[1]).toBe(true);
	});

	it('falls back to the first control of the row that took its place', () => {
		const { doc, list } = page();
		for (const row of list.children) row.children.splice(1, 1);
		expect(find(spotAt(list, 5), doc)).toBe(list.children[2].children[0]);
	});

	it('searches the whole page by name only when the list is gone', () => {
		const { doc, list, other } = page();
		list.connected = false;
		const gone = { ...spotAt(list, 1), list: { el: list as unknown as Element, key: null } };
		expect(find(gone, doc)).toBe(other);
	});

	it('finds the list again by its key when it was drawn anew', () => {
		const { doc, list } = page();
		const old = new El('ul');
		old.connected = false;
		const spot = { ...spotAt(list, 1), list: { el: old as unknown as Element, key: '[aria-label="Needs you"]' } };
		expect(find(spot, doc)).toBe(list.children[1].children[1]);
	});
});
