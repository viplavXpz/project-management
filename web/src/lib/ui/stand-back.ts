/**
 * When a page-wide key (Ask's "/", Find's Ctrl K) stands back: over a walk-through, or while a
 * dialog, a menu or a list is open. The panel or box it would open would move the page under the
 * walk-through's highlight, or fight the open thing's focus and keys.
 */
import { guides } from '$lib/guides/run.svelte';

export const OPEN_OVERLAY =
	'[data-state="open"]:is(.ui-dialog, .ui-overlay, [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"])';

export function keyStandsBack(): boolean {
	return !!guides.active || document.querySelector(OPEN_OVERLAY) !== null;
}
