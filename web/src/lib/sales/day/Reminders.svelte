<script lang="ts">
	/**
	 * Call-back reminders, mounted once in the signed-in layout (contract C6). Five minutes before a
	 * timed call-back on the rep's own Today it shows "Call-back in 5 minutes: Anita Rao" with Open
	 * (the lead's page), and stays until closed; opening the next lead does not take it down (UX
	 * round 2, no. 10). The browser notification, which can show on a locked screen, keeps the
	 * words without the name. The day is fetched when the area opens and again on a `sales_today`
	 * live hint; the timer only compares clock times, it never asks the server.
	 *
	 * Round 3 (sdr #6): a reminder goes once its lead is called (worked) or leaves the timed
	 * call-backs, read on that hint; one reminder shows at a time (a newer one replaces it), and a
	 * save's toast never pushes it out (`placeToast`).
	 *
	 * Round 4 (perf #6): a burst of hints reads Today once, half a second after the last one (as
	 * `NeedsEmailCard`), not once per hint.
	 */
	import { browser } from '$app/env';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { dismiss, toast, toasts } from '$lib/ui/toast.svelte';
	import { staleReminders } from '$lib/ui/toast-rules';
	import { repZone, zoneFromToday } from '../rep-zone';
	import { due, reminderKey, REMINDER_TEXT, type Timed } from './reminders';
	import type { Today } from './types';

	const CHECK_MS = 20_000;
	/** A burst of live hints (a bulk move, a top-up) waits this long after the last one. */
	const SETTLE_MS = 500;
	let timed: (Timed & { name: string })[] = [];
	const shown = new Set<string>();

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/today');
			if (!res.ok) return;
			const today = (await res.json()) as Today & { time_zone?: string | null };
			// The rep's own zone, from their day settings (read once here for the whole app).
			repZone.set(zoneFromToday(today));
			// A call-back already called (worked for now) is not reminded about, and its reminder goes.
			timed = today.sections
				.filter((s) => s.key === 'timed')
				.flatMap((s) => s.items.filter((i) => !i.worked).map((i) => ({ person_id: i.person_id, due_at: i.due_at ?? null, name: i.name })));
			for (const id of staleReminders(toasts, new Set(timed.map((t) => t.person_id)))) dismiss(id);
			check();
		} catch {
			// Offline for a moment: the next hint or page load tries again.
		}
	}

	function check() {
		for (const item of due(timed, new Date(), shown)) {
			shown.add(reminderKey(item));
			// One reminder at a time: the newer replaces the older.
			for (const id of staleReminders(toasts, new Set(), true)) dismiss(id);
			toast(item.name ? `${REMINDER_TEXT}: ${item.name}` : REMINDER_TEXT, {
				tone: 'warning',
				ms: 0,
				keep: true,
				link: { label: 'Open', href: `/sales/people/${item.person_id}` }
			});
			if (typeof Notification !== 'undefined' && Notification.permission === 'granted') {
				try {
					new Notification(REMINDER_TEXT, { tag: reminderKey(item) });
				} catch {
					// Some browsers only allow notifications from a service worker.
				}
			}
		}
	}

	let soon: ReturnType<typeof setTimeout> | undefined;
	function loadSoon() {
		clearTimeout(soon);
		soon = setTimeout(() => void load(), SETTLE_MS);
	}

	$effect(() => {
		if (!browser) return;
		void load();
		const stop = onLive(['sales_today'], loadSoon);
		const timer = setInterval(check, CHECK_MS);
		return () => {
			stop();
			clearInterval(timer);
			clearTimeout(soon);
		};
	});
</script>
