/**
 * Closing a dialog that holds typed text: Escape and Cancel ask once before it is lost, and do
 * nothing while a save runs. Use with `<Dialog dismissible={false}>` and
 * `<svelte:window onkeydowncapture={guard.escape} />` (before the dialog's own layer sees the key).
 */
import { confirmAction, confirmState } from '$lib/ui/confirm.svelte';

export function guardedClose(of: { open: () => boolean; busy: () => boolean; dirty: () => boolean; close: () => void }) {
	async function cancel() {
		if (of.busy() || confirmState.current) return;
		if (of.dirty()) {
			const ok = await confirmAction({
				title: 'Close without saving?',
				body: 'What you wrote here is not saved or sent.',
				confirmLabel: 'Close without saving',
				cancelLabel: 'Keep writing',
				danger: true
			});
			if (!ok) return;
		}
		of.close();
	}
	function escape(event: KeyboardEvent) {
		if (event.key !== 'Escape' || !of.open() || confirmState.current) return;
		// An open list or calendar inside the dialog takes this Escape for itself.
		if (document.querySelector('.ui-panel[data-state="open"]')) return;
		event.preventDefault();
		event.stopPropagation();
		void cancel();
	}
	return { cancel: () => void cancel(), escape };
}
