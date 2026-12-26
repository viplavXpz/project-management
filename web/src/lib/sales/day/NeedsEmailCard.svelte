<script lang="ts">
	/**
	 * "3 leads need an email" (owner's decisions, 23 Dec 2026): a small card that follows the rep on
	 * every sales page, in the page's bottom-left corner, listing their own open leads at Call back,
	 * Future prospect or Discovery call done (and Mail brochure or Meeting scheduled that came in
	 * without one) whose email is missing. Each lead: its name (to the lead), its status, an email
	 * box with Save, and "Won't share" (the client will not give one: the reminder stops for it).
	 *
	 * - Mounted once in the signed-in layout for people in sales; drawn on /sales pages only, and
	 *   only while leads remain.
	 * - Three ways it stands: the card (one line, the default), the list ("Show"), folded to a pill
	 *   ("Hide"). It "comes back on the next page or day": the list and a fold hold on their page
	 *   only (the open list stood over the lead page's work, UI review 23 Dec), so the next page
	 *   shows the one line. The day is read again each minute and when the window comes back (the
	 *   layout never unmounts it).
	 * - It keeps clear of the outcome form (hidden while one is open, so its Save is never under the
	 *   card), a call (the call card, an incoming call, the calling layout's dock), the table's bulk
	 *   bar, the not-logged-call banner (it stands above it, by the banner's own height,
	 *   `--wrapup-space`), and dialogs (they are above it). The toasts keep their own place (UI audit,
	 *   23 Dec: lifted over the card they stood mid-page), and the page keeps its height free at its
	 *   foot (`--needs-email-space`), so the last row's buttons scroll clear of it; a table fitted to
	 *   the window ends above it.
	 * - On a lead's page it starts as the pill too (round 7, 6.8: the one line lay over the page's
	 *   Activity box and buttons at rest); "1 needs an email" there opens it as anywhere.
	 * - On a phone it starts as the pill (UI audit, 23 Dec: the one line lay over a row and its Call
	 *   all the time), and the open list is the kit's Dialog (a bottom sheet there): the focus stays
	 *   in it, Escape and Back close it and the focus goes back to Show (UX round 2, no. 2). The
	 *   toasts lift over the pill or card there (`data-toast-above`: the stack is the screen's
	 *   width); on a wider screen they step aside of the card (`data-toast-beside`, UI round 2, no. 10).
	 * - "Won't share" is sent when its toast's time runs out (8 seconds, standing still while the
	 *   pointer or the focus is on it: one clock for both, round 3, ux #2), with Undo on the toast
	 *   (an allowed undo: the lead's own record): Undo puts the lead back. Leaving the page sends it
	 *   at once. Another toast taking its place does not send it early: the hold keeps the rest of
	 *   its 8 seconds itself (round 4, ux #6).
	 * - In the phone's sheet (a modal: the toast outside it cannot be reached) the row itself says
	 *   "Noted" with its own Undo until then; the focus goes to that Undo (which holds the clock,
	 *   like the toast's), and a line that stays in the sheet says it (round 4, ux #5). When a
	 *   noted row goes, the focus goes to the next email box, else to Close.
	 * - After a save or "won't share" on the card the focus goes to the next lead's email box, else
	 *   the heading. Enter while a save is in flight does nothing.
	 * - Read again on a `sales_today` live hint (an email added anywhere, a status changed).
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { tick } from 'svelte';
	import { api, postJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { MAIL } from '$lib/ui/icons';
	import { hold, release, toast, toasts, undoToast } from '$lib/ui/toast.svelte';
	import { EMAIL_INVALID, cleanEmail } from '../email-rule';
	import LeadStatus from '../people/table/LeadStatus.svelte';
	import { refusalSentence } from '../people/table/query';
	import { repZone } from '../rep-zone';
	import { carryMode, headline, keepMode, moreText, nextFocus, onSalesPage, pillText, putBack, readMode, startMode, without, type Mode, type NeedsEmail, type NeedsEmailItem } from './needs-email';

	let list = $state<NeedsEmail>({ total: 0, people: [] });
	let mode = $state<Mode>('card');
	let typed = $state<Record<string, string>>({});
	let busy = $state<string | null>(null);
	let rowError = $state<Record<string, string>>({});
	let toggle: HTMLButtonElement | undefined = $state();
	let heading: HTMLElement | undefined = $state();
	let closeBtn: HTMLButtonElement | undefined = $state();
	/** What the phone's sheet last said, in its own status line (round 4, ux #5). */
	let said = $state('');
	/** Now, read again each minute and when the window comes back, so a new day is seen. */
	let clock = $state(Date.now());

	const path = $derived(page.url.pathname);
	const here = $derived(onSalesPage(path));
	/** A lead's own page (`/sales/people/<id>`), where it starts folded. */
	const leadPage = $derived(/^\/sales\/people\/[^/]+$/.test(path));
	const day = $derived(repZone.today(new Date(clock)));
	const shown = $derived(here && list.total > 0);

	let seq = 0;
	async function load() {
		const mine = ++seq;
		try {
			const res = await api(fetch, '/api/sales/me/needs-email');
			// The body is always read, even when a newer load has overtaken this one: a response left
			// unread stays open in the browser until it is collected, and the page never goes quiet
			// (round 5, 8.1: a test waiting for the network to settle timed out on it).
			if (!res.ok) {
				await res.body?.cancel();
				return;
			}
			const body = (await res.json()) as NeedsEmail;
			if (mine !== seq) return;
			// A "won't share" still held for its Undo stays out of the list (in the phone's sheet it
			// stays, saying "Noted", with its Undo).
			list = [...held.keys()].reduce((l, id) => (noted[id] ? l : without(l, id)), body);
		} catch {
			// Offline for a moment: the next hint or page tries again.
		}
	}

	let soon: ReturnType<typeof setTimeout> | undefined;
	function loadSoon() {
		clearTimeout(soon);
		soon = setTimeout(() => void load(), 400);
	}

	// Read when a sales page opens (each page: cheap, and right after a save elsewhere), and on a
	// live hint.
	$effect(() => {
		void page.url.pathname;
		if (!browser || !here) return;
		void load();
		const stop = onLive(['sales_today'], loadSoon);
		return () => {
			stop();
			clearTimeout(soon);
		};
	});
	// The clock: a minute's tick, and at once when the window is shown again.
	$effect(() => {
		if (!browser) return;
		const now = () => (clock = Date.now());
		const every = setInterval(now, 60_000);
		const back = () => document.visibilityState === 'visible' && now();
		document.addEventListener('visibilitychange', back);
		return () => {
			clearInterval(every);
			document.removeEventListener('visibilitychange', back);
		};
	});
	// The choice of this page and day: the next page or a new day brings the card back (and the
	// fold is forgotten, so coming back to its page shows the card too).
	let phone = $state(browser && window.matchMedia('(max-width: 767px)').matches);
	$effect(() => {
		if (!browser) return;
		const q = window.matchMedia('(max-width: 767px)');
		const set = () => (phone = q.matches);
		q.addEventListener('change', set);
		return () => q.removeEventListener('change', set);
	});
	// The day the choice was last read under, and the zone it was read in: when the rep's zone
	// arrives and moves the day, the choice of this moment is carried over (test coverage round 2,
	// no. 19: a browser in UTC after 18:30 dropped it a moment after it was made).
	let seen: { day: string; zone: string; path: string } | null = null;
	$effect(() => {
		if (!browser) return;
		const zone = repZone.zone;
		if (seen && seen.zone !== zone && seen.path === path) carryMode(seen.day, day, path);
		seen = { day, zone, path };
		// Each page and day starts afresh (a pill on a phone, else the one line) unless a choice was
		// made on this very page; what it starts as is kept, so a fold elsewhere is forgotten.
		const m = readMode(day, path, startMode(phone || leadPage));
		mode = m;
		keepMode(m, day, path);
	});

	function setMode(m: Mode) {
		mode = m;
		keepMode(m, day, path);
		void tick().then(() => toggle?.focus());
	}

	/** The lead `id` left the list: the focus goes to the next one's email box, else the heading. */
	async function left(id: string) {
		const next = nextFocus(list, id);
		list = without(list, id);
		await tick();
		const box = next ? document.getElementById(`needs-email-${next}`) : null;
		(box ?? heading)?.focus();
	}

	/** The card's height and its gap on `<html>` (`--needs-email-space`), so the page keeps that
	 *  much room at its foot; 0 while it is out of the way (hidden) and once it is gone. */
	function room(node: HTMLElement) {
		const root = document.documentElement;
		// On a laptop the open list stands over the page for a moment, like a menu: the page keeps
		// the card's resting room only, so a table fitted to the window does not shrink under it. On
		// a phone the open list is a dialog; the card under it keeps its own room (the pill's on a
		// phone, under the last row: UI round 2, no. 1).
		let rest = 0;
		const write = () => {
			const full = Math.ceil(node.getBoundingClientRect().height);
			if (mode !== 'open') rest = full;
			const h = mode === 'open' && !phone ? rest : full;
			root.style.setProperty('--needs-email-space', h > 0 ? `${h + 16}px` : '0px');
		};
		const sizes = new ResizeObserver(write);
		sizes.observe(node);
		write();
		return {
			destroy() {
				sizes.disconnect();
				root.style.removeProperty('--needs-email-space');
			}
		};
	}

	/** The next lead with an email box to type in (a noted one has none), after this one, else
	 *  before it; null when there is none. */
	function nextBox(id: string): string | null {
		const open = (p: NeedsEmailItem) => p.id !== id && !noted[p.id];
		const at = list.people.findIndex((p) => p.id === id);
		return (list.people.slice(at + 1).find(open) ?? list.people.slice(0, Math.max(0, at)).reverse().find(open))?.id ?? null;
	}

	/** In the sheet: the focus to the next email box, else to Close (round 4, ux #5). */
	function focusOnInSheet(next: string | null) {
		((next ? document.getElementById(`needs-email-${next}`) : null) ?? closeBtn)?.focus();
	}

	async function save(id: string, name: string) {
		const email = cleanEmail(typed[id]);
		if (!email) {
			rowError = { ...rowError, [id]: EMAIL_INVALID };
			return;
		}
		busy = id;
		try {
			const res = await postJson(fetch, `/api/sales/people/${id}/email`, { email });
			if (!res.ok) {
				rowError = { ...rowError, [id]: refusalSentence(await res.json().catch(() => null)) };
				return;
			}
			if (inSheet) {
				const next = nextBox(id);
				list = without(list, id);
				said = `Email added for ${name}.`;
				await tick();
				focusOnInSheet(next);
			} else await left(id);
			toast(`Email added for ${name}`);
			loadSoon();
		} catch {
			rowError = { ...rowError, [id]: 'We could not reach the server. Try again.' };
		} finally {
			busy = null;
		}
	}

	// "Won't share" is held for the toast's Undo and sent when the toast's time runs out (its 8 s,
	// paused while the pointer or the focus is on it: round 3, ux #2); leaving the page sends it at
	// once. While the toast is up, its clock is the one; if another toast takes its place first, the
	// hold runs the rest of the 8 s on its own clock (round 4, ux #6), which the row's Undo in the
	// sheet also stands still while it has the focus.
	const HOLD_MS = 8000;
	interface Held {
		toastId: number | null;
		item: NeedsEmailItem;
		index: number;
		name: string;
		/** When it was noted. */
		at: number;
		/** The hold's own clock, once the toast is gone (or could not be shown). */
		left: number;
		since: number;
		timer?: ReturnType<typeof setTimeout>;
		/** The row's own Undo has the focus: the clock stands still. */
		paused: boolean;
	}
	const held = new Map<string, Held>();
	function runHold(id: string) {
		const h = held.get(id);
		if (!h || h.timer || h.paused) return;
		h.since = Date.now();
		h.timer = setTimeout(() => void sendWont(id), h.left);
	}
	function pauseHold(id: string) {
		const h = held.get(id);
		if (!h) return;
		h.paused = true;
		if (h.toastId !== null) return hold(h.toastId);
		if (!h.timer) return;
		clearTimeout(h.timer);
		h.timer = undefined;
		h.left = Math.max(1000, h.left - (Date.now() - h.since));
	}
	function resumeHold(id: string) {
		const h = held.get(id);
		if (!h) return;
		h.paused = false;
		if (h.toastId !== null) return release(h.toastId);
		runHold(id);
	}
	/** In the phone's sheet: the leads noted as "won't share", still in their place with Undo. */
	let noted = $state<Record<string, string>>({});
	const inSheet = $derived(phone && mode === 'open');
	const unnoted = (id: string) => Object.fromEntries(Object.entries(noted).filter(([k]) => k !== id));

	async function wontShare(id: string, name: string) {
		const index = list.people.findIndex((p) => p.id === id);
		if (index < 0 || held.has(id)) return;
		const item = list.people[index];
		const text = `Noted: ${name} won't share an email`;
		// In the phone's sheet the row says Noted with its own Undo, so no toast repeats it (round 5,
		// 8.8: it showed twice, with two Undos); the hold keeps its own 8 s there.
		if (!inSheet) toast(text, { undo: () => undoWont(id), ms: HOLD_MS });
		const shown = inSheet ? null : (toasts.findLast((t) => t.text === text)?.id ?? null);
		const now = Date.now();
		held.set(id, { toastId: shown, item, index, name, at: now, left: HOLD_MS, since: now, paused: false });
		// No toast to follow (it could not be shown): the hold keeps its own 8 s.
		if (shown === null) runHold(id);
		if (inSheet) {
			noted = { ...noted, [id]: name };
			said = `Noted: ${name} won't share an email. Undo is beside it.`;
			await tick();
			// Its own Undo, in its place (round 4, ux #5: the focus fell out of the sheet).
			(document.querySelector(`[data-person="${id}"] [data-testid="needs-email-noted-undo"]`) as HTMLElement | null)?.focus();
		} else await left(id);
	}

	// The toast went. Its time ran out (8 s or more since it was noted: a hold only lengthens it):
	// the "won't share" goes now. Taken off early by another toast: the hold keeps the rest of its
	// 8 s itself (round 4, ux #6). Undo takes the hold away before the toast goes, so nothing is
	// sent then.
	$effect(() => {
		const up = new Set(toasts.map((t) => t.id));
		for (const [id, h] of held) {
			if (h.toastId === null || up.has(h.toastId)) continue;
			const gone = Date.now() - h.at;
			h.toastId = null;
			if (gone >= HOLD_MS - 50 && !h.paused) void sendWont(id);
			else {
				h.left = Math.max(1000, HOLD_MS - gone);
				runHold(id);
			}
		}
	});

	/** The row's own Undo in the sheet: the toast's Undo (one clock, one undo). */
	function undoInRow(id: string) {
		const h = held.get(id);
		const name = h?.name ?? noted[id] ?? '';
		if (!(h?.toastId != null && undoToast(h.toastId))) undoWont(id);
		said = name ? `${name} is back in the list.` : '';
		void tick().then(() => document.getElementById(`needs-email-${id}`)?.focus());
	}

	/** Undo: the lead comes back where it was, and nothing is sent. */
	function undoWont(id: string) {
		const h = held.get(id);
		if (!h) {
			toast('Already noted. Add their email on the lead page once you have it.');
			return;
		}
		clearTimeout(h.timer);
		held.delete(id);
		if (noted[id]) noted = unnoted(id);
		list = putBack(list, h.item, h.index);
	}

	async function sendWont(id: string, leaving = false) {
		const h = held.get(id);
		if (!h) return;
		clearTimeout(h.timer);
		held.delete(id);
		if (noted[id]) {
			// The row goes: a focus on its Undo goes on to the next email box, else to Close.
			const row = document.querySelector(`[data-person="${id}"]`);
			const focused = !!row && row.contains(document.activeElement);
			const next = nextBox(id);
			noted = unnoted(id);
			list = without(list, id);
			if (focused) void tick().then(() => focusOnInSheet(next));
		}
		try {
			const res = await postJson(fetch, `/api/sales/people/${id}/email-wont-share`, {}, { keepalive: leaving });
			if (leaving) return;
			if (!res.ok) {
				const body = (await res.json().catch(() => null)) as { code?: string } | null;
				// The lead no longer needs one (an email added, or its status moved on elsewhere): it
				// simply stays off the card.
				if (!(res.status === 409 && body?.code === 'not_needed')) {
					list = putBack(list, h.item, h.index);
					rowError = { ...rowError, [id]: refusalSentence(body) };
					toast(`${h.name}: ${refusalSentence(body)}`, 'error');
				}
			}
			loadSoon();
		} catch {
			if (leaving) return;
			list = putBack(list, h.item, h.index);
			rowError = { ...rowError, [id]: 'We could not reach the server. Try again.' };
		}
	}

	// A held "won't share" goes before the page does (a reload, a closed tab).
	$effect(() => {
		if (!browser) return;
		const flush = () => {
			for (const id of [...held.keys()]) void sendWont(id, true);
		};
		window.addEventListener('pagehide', flush);
		return () => window.removeEventListener('pagehide', flush);
	});

	function onkey(e: KeyboardEvent, id: string, name: string) {
		if (e.key === 'Enter') {
			e.preventDefault();
			if (busy) return;
			void save(id, name);
		}
	}
</script>

{#snippet rows(sheet: boolean)}
	<ul id="needs-email-list" class="list" class:sheet data-testid="needs-email-list">
		{#each list.people as p (p.id)}
			<li class="row" data-testid="needs-email-row" data-person={p.id}>
				{#if sheet && noted[p.id]}
				<!-- Noted, in the row's own place inside the sheet (the toast outside it cannot be
				     reached there): its Undo holds the same clock as the toast's. -->
				<p class="noted" data-testid="needs-email-noted">
					Noted: {p.name} won't share an email.
					<button
						type="button"
						class="btn quiet small"
						onclick={() => undoInRow(p.id)}
						onfocusin={() => pauseHold(p.id)}
						onfocusout={() => resumeHold(p.id)}
						data-testid="needs-email-noted-undo">Undo</button
					>
				</p>
				{:else}
				<div class="who">
					<a href="/sales/people/{p.id}" class="name" data-testid="needs-email-name">{p.name}</a>
					<LeadStatus label={p.status_label} />
				</div>
				{#if p.company_name}<p class="company" title={p.company_name}>{p.company_name}</p>{/if}
				<div class="add">
					<label class="sr-only" for="needs-email-{p.id}">Email for {p.name}</label>
					<input
						id="needs-email-{p.id}"
						class="input"
						type="email"
						inputmode="email"
						autocomplete="off"
						spellcheck="false"
						placeholder="name@company.com"
						maxlength="254"
						aria-describedby={rowError[p.id] ? `needs-email-err-${p.id}` : undefined}
						aria-invalid={rowError[p.id] ? 'true' : undefined}
						bind:value={typed[p.id]}
						oninput={() => rowError[p.id] && (rowError = { ...rowError, [p.id]: '' })}
						onkeydown={(e) => onkey(e, p.id, p.name)}
						data-testid="needs-email-input"
					/>
					<button type="button" class="btn quiet small" aria-disabled={busy === p.id ? 'true' : undefined} onclick={() => !busy && save(p.id, p.name)} data-testid="needs-email-save">Save</button>
				</div>
				{#if rowError[p.id]}<p class="err" id="needs-email-err-{p.id}" role="alert">{rowError[p.id]}</p>{/if}
				<button type="button" class="btn text small wont" aria-disabled={busy === p.id ? 'true' : undefined} onclick={() => !busy && wontShare(p.id, p.name)} data-testid="needs-email-wont-share">
					Client won't share an email
				</button>
				{/if}
			</li>
		{/each}
	</ul>
	{#if moreText(list.people.length, list.total)}<p class="more">{moreText(list.people.length, list.total)}</p>{/if}
	<!-- In the sheet: what was just done, read out; always in the sheet, so its change is heard. -->
	{#if sheet}<p class="sr-only" role="status" data-testid="needs-email-said">{said}</p>{/if}
{/snippet}

{#if shown}
	<section
		class="needs-email"
		class:open={mode === 'open' && !phone}
		class:folded={mode === 'folded'}
		aria-labelledby="needs-email-h"
		use:room
		data-toast-above={phone ? '' : undefined}
		data-toast-beside={phone ? undefined : ''}
		data-testid="needs-email"
	>
		{#if mode === 'folded'}
			<h2 id="needs-email-h" class="sr-only" tabindex="-1" bind:this={heading}>{headline(list.total)}</h2>
			<button type="button" class="btn quiet small pill" bind:this={toggle} aria-expanded="false" onclick={() => setMode('card')} data-testid="needs-email-pill">
				<Icon path={MAIL} />
				{pillText(list.total)}
			</button>
		{:else}
			<div class="head">
				<span class="mail" aria-hidden="true"><Icon path={MAIL} /></span>
				<h2 id="needs-email-h" tabindex="-1" bind:this={heading}>{headline(list.total)}</h2>
				<div class="tools">
					<button type="button" class="btn quiet small" bind:this={toggle} aria-expanded={mode === 'open'} aria-controls={mode === 'open' ? 'needs-email-list' : undefined} onclick={() => setMode(mode === 'open' ? 'card' : 'open')} data-testid="needs-email-show">
						{mode === 'open' ? 'Less' : 'Show'}
					</button>
					<button type="button" class="btn quiet small" onclick={() => setMode('folded')} data-testid="needs-email-hide">Hide</button>
				</div>
			</div>
			{#if mode === 'open' && !phone}{@render rows(false)}{/if}
		{/if}
	</section>
	{#if phone}
		<!-- The open list on a phone: a real modal sheet (UX round 2, no. 2). -->
		<Dialog bind:open={() => mode === 'open', (v) => !v && mode === 'open' && setMode('card')} title={headline(list.total)} class="needs-email-sheet">
			{@render rows(true)}
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" bind:this={closeBtn} onclick={() => setMode('card')} data-testid="needs-email-close">Close</button>
			</div>
		</Dialog>
	{/if}
{/if}

<style>
	/* The page's bottom-left corner, on whatever stands at its foot (the phone's bottom bar, a call
	   strip); under the call card, toasts, dialogs and menus. */
	.needs-email {
		position: fixed;
		left: calc(var(--page-left) + var(--space-4));
		/* Above the "Your call is not logged yet" banner while it shows (its height, written by it). */
		bottom: calc(var(--page-bottom, 0px) + var(--space-4) + var(--wrapup-space, 0px));
		z-index: calc(var(--z-panel) - 10);
		/* Wide enough for "44 leads need an email" beside Show and Hide on one line. */
		width: min(24rem, calc(100vw - var(--page-left) - 2 * var(--space-4)));
		display: grid;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-card);
		background: var(--surface-2);
		color: var(--text);
		box-shadow: var(--shadow-float);
	}
	.needs-email.folded {
		width: auto;
		padding: 0;
		border: 0;
		background: transparent;
		box-shadow: none;
	}
	/* Out of the way while an outcome is logged, a call is docked in the queue's column, or rows
	   are selected for a bulk change: their buttons stand where the card would. */
	:global(html:has([data-testid='outcome-form'])) .needs-email,
	:global(html[data-call-dock]) .needs-email,
	:global(html[data-call-card]) .needs-email,
	:global(html:has([data-testid='incoming-card'])) .needs-email,
	:global(html:has([data-testid='bulk-bar'])) .needs-email {
		display: none;
	}
	.mail {
		display: inline-flex;
		flex: none;
		color: var(--text-2);
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 32px;
	}
	h2 {
		outline-offset: 2px;
		flex: 1 1 auto;
		min-width: 0;
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.tools {
		display: flex;
		gap: var(--space-1);
		flex: none;
	}
	/* Above the kit's \`.btn.quiet\` (transparent) whatever order the sheets load in (round 5, 8.8:
	   the list's text ran through the pill when it loaded first). */
	.needs-email .pill {
		gap: var(--space-2);
		background: var(--surface-2);
		border: 1px solid var(--control-line);
		box-shadow: var(--shadow-float);
	}
	/* The focus ring of the first and last boxes stays inside the scroller (round 3, ui #7: it was
	   clipped): room inside, given back outside. */
	.list {
		display: grid;
		margin: calc(-1 * var(--space-1));
		padding: var(--space-1);
		list-style: none;
		max-height: min(50vh, 26rem);
		overflow-y: auto;
		overscroll-behavior: contain;
		border-top: 1px solid var(--border);
	}
	/* In the phone's sheet the sheet scrolls, not the list. */
	.list.sheet {
		max-height: none;
		overflow: visible;
	}
	.noted {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		color: var(--text-strong);
	}
	/* Ruled rows, never a box in the box (UI audit, 23 Dec). */
	.row {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.row:last-child {
		border-bottom: 0;
	}
	.who {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		min-width: 0;
	}
	.name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--text-strong);
		font: var(--t-strong);
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.company,
	.more {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	/* One line, cut with "…" (the whole name is its tooltip). */
	.company {
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.add {
		display: flex;
		gap: var(--space-2);
	}
	.add input {
		flex: 1 1 auto;
		min-width: 0;
	}
	/* The text button's words line up with the email box above it (round 5, 8.8: \`.btn.text\`'s
	   padding won when it loaded later, 13 px in). */
	.row .wont {
		justify-self: start;
		padding-inline: 0;
	}
	.err {
		margin: 0;
		font: var(--t-label);
		color: var(--danger, var(--text-strong));
	}
	/* A phone: the full width between the gutters, over the bottom bar. */
	@media (max-width: 767px) {
		.needs-email:not(.folded) {
			left: var(--space-4);
			right: var(--space-4);
			width: auto;
		}
		/* The heading and Show and Hide keep one line on a phone: the icon steps aside and the
		   heading takes the small buttons' size. */
		.head .mail {
			display: none;
		}
		h2 {
			font: var(--t-label);
			font-weight: 600;
		}
	}
</style>
