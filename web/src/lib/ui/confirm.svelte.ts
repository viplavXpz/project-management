/**
 * Ask before anything that cannot be undone. `await confirmAction({...})` resolves true when the
 * person confirms and false when they cancel or press Escape. One dialog serves the whole app
 * (rendered by `ConfirmHost.svelte` in the root layout).
 */

export interface ConfirmRequest {
	title: string;
	body?: string;
	/** An extra warning under the body, with a test id of its own. */
	note?: { text: string; testid: string };
	/** A test id for the confirm button. */
	confirmTestid?: string;
	/** Optional list shown under the body (for example the dates a send will ask the client to confirm). */
	items?: string[];
	/** A heading for the list ("What the client will see:"). */
	itemsLabel?: string;
	/** Optional sentence shown after the list. */
	after?: string;
	confirmLabel: string;
	/** Red confirm button for destructive actions. */
	danger?: boolean;
	cancelLabel?: string;
}

interface Pending extends ConfirmRequest {
	resolve: (ok: boolean) => void;
}

export const confirmState = $state<{ current: Pending | null }>({ current: null });

export function confirmAction(request: ConfirmRequest): Promise<boolean> {
	return new Promise((resolve) => {
		confirmState.current?.resolve(false);
		confirmState.current = { ...request, resolve };
	});
}
