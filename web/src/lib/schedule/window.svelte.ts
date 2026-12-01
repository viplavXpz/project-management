/**
 * The schedule's data in the browser (Plan 5 D12, D19): one window of `GET /api/schedule`,
 * refetched as the view moves (the visible range plus one width on each side, when the view
 * comes within a quarter width of an edge; debounced 150 ms; a newer fetch aborts the older
 * one), after every write, on window focus and every 60 s while the page is visible.
 *
 * Plan 7 (D24): a live hint about planning, the schedule or work refreshes at once, and while
 * live updates are healthy the timer is a slow fallback (every 5 minutes); after 30 s without
 * live it is every 60 s again.
 */
import { api } from '$lib/api/client';
import { isLiveHealthy, onLive } from '$lib/live/connection.svelte';
import { errorText } from '$lib/admin/errors';
import { dayFromNumber, dayNumber } from './dates';
import type { ScheduleView } from './types';
import { needsRefetch, wantedWindow } from './virtual';

const DEBOUNCE_MS = 150;
const REFRESH_MS = 60_000;
/** The fallback pace while live updates are healthy. */
const LIVE_REFRESH_MS = 300_000;

export class ScheduleWindow {
	// Raw: a window is replaced whole, never edited, so it needs no deep reactive proxy (reading
	// 5,000 bars through one cost most of the year zoom's layout time).
	data = $state.raw<ScheduleView | null>(null);
	/** A sentence when the last fetch failed (the data shown is the previous window). */
	error = $state<string | null>(null);
	loading = $state(false);
	/** How many fetches finished (tests and the status line read it). */
	fetches = $state(0);

	#controller: AbortController | null = null;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#wanted: { from: number; to: number } | null = null;
	#lastRefresh = Date.now();

	constructor(initial: ScheduleView | null) {
		this.data = initial;
		if (initial) this.#wanted = { from: dayNumber(initial.from), to: dayNumber(initial.to) };
	}

	/** The window the data covers, as day numbers. */
	get covered(): { from: number; to: number } | null {
		return this.data ? { from: dayNumber(this.data.from), to: dayNumber(this.data.to) } : null;
	}

	/** The visible days moved (day numbers): fetch a new window when they near an edge. */
	ensure(first: number, last: number) {
		const pending = this.#wanted;
		if (!needsRefetch(pending, first, last)) return;
		const want = wantedWindow(first, last);
		this.#wanted = want;
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = setTimeout(() => {
			this.#timer = null;
			void this.load(want.from, want.to);
		}, DEBOUNCE_MS);
	}

	/** Fetch exactly `[from, to]` (day numbers) now, aborting any fetch still running. */
	async load(from: number, to: number) {
		this.#controller?.abort();
		const controller = new AbortController();
		this.#controller = controller;
		this.loading = true;
		try {
			const res = await api(
				fetch,
				`/api/schedule?from=${dayFromNumber(from)}&to=${dayFromNumber(to)}`,
				{ signal: controller.signal }
			);
			if (controller.signal.aborted) return;
			if (!res.ok) {
				this.error = await errorText(res);
				return;
			}
			this.data = (await res.json()) as ScheduleView;
			this.error = null;
			this.fetches += 1;
		} catch (e) {
			if ((e as Error)?.name === 'AbortError') return;
			this.error = 'Could not load the schedule. Check your connection; it will try again.';
		} finally {
			if (this.#controller === controller) {
				this.loading = false;
				this.#controller = null;
			}
		}
	}

	/** Fetch the current window again (after a write, on focus, on the timer). */
	refresh() {
		this.#lastRefresh = Date.now();
		const w = this.#wanted ?? this.covered;
		if (w) void this.load(w.from, w.to);
	}

	/**
	 * Refresh on window focus, on a live hint, and every 60 s while the page is visible (every
	 * 5 minutes while live updates are healthy). Returns the cleanup (call it from an
	 * `$effect`).
	 */
	keepFresh(): () => void {
		const onFocus = () => this.refresh();
		const timer = setInterval(() => {
			if (document.visibilityState !== 'visible') return;
			if (isLiveHealthy() && Date.now() - this.#lastRefresh < LIVE_REFRESH_MS) return;
			this.refresh();
		}, REFRESH_MS);
		const offLive = onLive(['schedule', 'planning', 'work'], () => this.refresh());
		window.addEventListener('focus', onFocus);
		return () => {
			clearInterval(timer);
			offLive();
			window.removeEventListener('focus', onFocus);
			this.#controller?.abort();
			if (this.#timer) clearTimeout(this.#timer);
		};
	}
}
