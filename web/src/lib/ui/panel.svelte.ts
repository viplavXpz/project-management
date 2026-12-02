/**
 * Which thing is open in the side panel, kept in the address (`?open=<id>`): a link to it works,
 * Back closes it, and the page's data is not loaded again. Typed text is never lost without a
 * question: `dirty` guards the close button, Escape, Back, another row and a link away.
 *
 * ```ts
 * const panel = usePanel({ dirty: () => form.dirty });
 * panel.id;        // string | null
 * panel.open(id);  // from a row; another id swaps the content, the same id closes it
 * panel.close();
 * ```
 */
import { afterNavigate, beforeNavigate, goto, invalidateAll } from '$app/navigation';
import { confirmAction } from './confirm.svelte';

export interface Panel {
	readonly id: string | null;
	open(id: string): void;
	close(): void;
}

export function usePanel({
	param = 'open',
	dirty = () => false,
	refresh = false
}: {
	param?: string;
	dirty?: () => boolean;
	/** Load the page's data again after each step of the panel: a step in the history stops a reload
	 *  that is still running (a save's, or a live hint's), and the rows would stay old. */
	refresh?: boolean;
} = {}): Panel {
	let id = $state<string | null>(null);
	// The entry `open` added: closing goes back to the one before it instead of adding another.
	let pushed = false;
	let asking = false;
	let leaving = false;

	const inAddress = () => new URL(location.href).searchParams.get(param);

	async function mayLose(): Promise<boolean> {
		if (!dirty()) return true;
		if (asking) return false;
		asking = true;
		const ok = await confirmAction({
			title: 'Close without saving?',
			body: 'What you typed here is not saved yet.',
			confirmLabel: 'Close without saving',
			cancelLabel: 'Keep editing',
			danger: true
		});
		asking = false;
		return ok;
	}

	async function write(next: string | null, replace: boolean) {
		const url = new URL(location.href);
		if (next === null) url.searchParams.delete(param);
		else url.searchParams.set(param, next);
		await goto(url, { shallow: true, replace });
		if (refresh) void invalidateAll().catch(() => {});
	}

	async function open(next: string) {
		if (next === id) return close();
		if (!(await mayLose())) return;
		const replace = id !== null;
		id = next;
		if (!replace) pushed = true;
		await write(next, replace);
	}

	async function close() {
		if (id === null || !(await mayLose())) return;
		id = null;
		if (pushed) {
			pushed = false;
			history.back();
		} else {
			await write(null, true);
		}
	}

	// Back and Forward between the page's own entries. The browser has already moved.
	$effect(() => {
		const onpop = async () => {
			const next = inAddress();
			if (refresh) setTimeout(() => void invalidateAll().catch(() => {}), 0);
			if (next === id) return;
			if (!(await mayLose())) {
				// Stay: put the entry back.
				await write(id, false);
				return;
			}
			id = next;
			pushed = next !== null;
		};
		window.addEventListener('popstate', onpop);
		return () => window.removeEventListener('popstate', onpop);
	});

	afterNavigate((nav) => {
		leaving = false;
		if (nav.shallow) return;
		id = inAddress();
		pushed = false;
	});

	beforeNavigate((nav) => {
		if (nav.shallow || leaving || !dirty()) return;
		if (nav.willUnload) return nav.cancel(); // the browser asks
		if (!nav.to) return;
		const to = nav.to.url;
		nav.cancel();
		void mayLose().then((ok) => {
			if (!ok) return;
			leaving = true;
			void goto(to).catch(() => window.location.assign(to));
		});
	});

	return {
		get id() {
			return id;
		},
		open: (next) => void open(next),
		close: () => void close()
	};
}
