import { describe, expect, it } from 'vitest';
import { markDialogOpen, markPanelOpen } from './dialog-flag';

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

describe('html[data-panel] (a side panel and the Ask panel)', () => {
	it('stays while either panel is open: closing one never clears the other', () => {
		const r = root();
		const side = markPanelOpen(r);
		const ask = markPanelOpen(r);
		expect(r.attrs.get('data-panel')).toBe('open');
		side();
		expect(r.attrs.get('data-panel')).toBe('open');
		ask();
		expect(r.attrs.has('data-panel')).toBe(false);
	});
	it('is counted apart from the dialog flag', () => {
		const r = root();
		const panel = markPanelOpen(r);
		const dialog = markDialogOpen(r);
		dialog();
		expect(r.attrs.get('data-panel')).toBe('open');
		expect(r.attrs.has('data-dialog-open')).toBe(false);
		panel();
	});
});
