/**
 * Ask before anything that cannot be undone. `await confirmAction({...})` resolves true when the
 * person confirms and false when they cancel or press Escape. One dialog serves the whole app
 * (rendered by `ConfirmHost.svelte` in the root layout).
 */

export interface ConfirmRequest {
	title: string;
	body?: string;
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
