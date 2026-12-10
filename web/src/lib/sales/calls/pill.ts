import type { Dock } from './phone.svelte';

/** The words of the phone pill beside the bell: Ready, On call, Offline. Empty when calling is
 *  not set up for the rep (no pill). */
export function pillLabel(dock: Dock, onCall: boolean): string {
	if (dock === 'off') return '';
	if (onCall) return 'On call';
	if (dock === 'other_tab') return 'Phone in another tab';
	return dock === 'ready' ? 'Ready' : 'Offline';
}
