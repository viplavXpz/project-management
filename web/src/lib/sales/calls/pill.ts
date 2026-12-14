import type { Dock } from './phone.svelte';

/** The words of the phone pill beside the bell: Ready, On call, Offline. Empty when calling is
 *  not set up for the rep (no pill). */
export function pillLabel(dock: Dock, onCall: boolean): string {
	if (dock === 'off') return '';
	if (onCall) return 'On call';
	if (dock === 'other_tab') return 'Phone in another tab';
	return dock === 'ready' ? 'Ready' : 'Offline';
}

/** The words of the phone's row in the sidebar's foot (spec Part 1): "Phone ready", "On a call"
 *  (the timer is drawn beside it, never announced), "Phone offline". Empty without calling. */
export function rowLabel(dock: Dock, onCall: boolean): string {
	if (dock === 'off') return '';
	if (onCall) return 'On a call';
	if (dock === 'other_tab') return 'Phone in another tab';
	return dock === 'ready' ? 'Phone ready' : 'Phone offline';
}
