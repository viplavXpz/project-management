/**
 * Leaving a page while files are uploading (F-2). Closing the tab or going to another site is
 * caught by `beforeunload`; a SvelteKit link or back button never fires it and would silently
 * stop every upload on the page. Each uploader calls `guardNavigation` from its
 * `beforeNavigate`: while anything is busy the navigation is cancelled and the person is asked
 * once (however many uploaders the page has); if they choose to leave, it goes ahead.
 */
import { goto, type BeforeNavigate } from '$app/navigation';
import { confirmAction } from '$lib/ui/confirm.svelte';

let approvedUntil = 0;
let asking = false;

export function guardNavigation(nav: BeforeNavigate, busy: boolean): void {
	// A full page unload (tab closed, another site) asks through `beforeunload` instead.
	if (!busy || nav.willUnload || nav.shallow || !nav.to) return;
	if (Date.now() < approvedUntil) return;
	nav.cancel();
	if (asking) return;
	asking = true;
	const to = nav.to.url;
	void confirmAction({
		title: 'Leave this page while files are uploading?',
		body: 'The uploads on this page stop. You can continue them later under “Unfinished uploads” by choosing the same files again.',
		confirmLabel: 'Leave page',
		cancelLabel: 'Stay and keep uploading',
		danger: true
	}).then((ok) => {
		asking = false;
		if (!ok) return;
		approvedUntil = Date.now() + 5000;
		void goto(to).catch(() => {
			window.location.assign(to);
		});
	});
}
