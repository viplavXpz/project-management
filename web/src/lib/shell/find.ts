/**
 * The hook between the shell's Find button and Find itself (Task F1): the sidebar's Find item and
 * the phone strip's magnifier call `openFind()`; Find listens for `FIND_EVENT` on `window`.
 */
export const FIND_EVENT = 'xp:find';

export function openFind() {
	window.dispatchEvent(new CustomEvent(FIND_EVENT));
}
