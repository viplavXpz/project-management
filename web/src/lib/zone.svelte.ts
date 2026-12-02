import { useZoneSource } from './format';

/** The viewer's zone as reactive state: screens that show times redraw when it becomes known. */
const state = $state<{ zone: string | null }>({ zone: null });

useZoneSource(() => state.zone);

export function setReactiveZone(zone: string | null | undefined): void {
	if (!zone) return;
	try {
		new Intl.DateTimeFormat('en-GB', { timeZone: zone });
		state.zone = zone;
	} catch {
		// An unknown zone name: keep the one we have.
	}
}
