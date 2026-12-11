import { describe, expect, it } from 'vitest';
import { markDialogOpen } from './dialog-flag';

function root() {
	const attrs = new Map<string, string>();
	return {
		attrs,
		setAttribute: (k: string, v: string) => void attrs.set(k, v),
		removeAttribute: (k: string) => void attrs.delete(k)
	};
}

describe('html[data-dialog-open] (R8)', () => {
	it('is set while any dialog or sheet is open, and cleared when the last one closes', () => {
		const r = root();
		const a = markDialogOpen(r);
		expect(r.attrs.has('data-dialog-open')).toBe(true);
		const b = markDialogOpen(r);
		a();
		expect(r.attrs.has('data-dialog-open')).toBe(true);
		b();
		expect(r.attrs.has('data-dialog-open')).toBe(false);
	});
	it('a release twice counts once', () => {
		const r = root();
		const a = markDialogOpen(r);
		const b = markDialogOpen(r);
		a();
		a();
		expect(r.attrs.has('data-dialog-open')).toBe(true);
		b();
		expect(r.attrs.has('data-dialog-open')).toBe(false);
	});
});
