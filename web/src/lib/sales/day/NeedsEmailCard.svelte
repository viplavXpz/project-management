<script lang="ts">
	/**
	 * "3 leads need an email" (owner's decisions, 23 Dec 2026): the list of the rep's own open leads
	 * at Call back, Future prospect or Discovery call done (and Mail brochure or Meeting scheduled
	 * that came in without one) whose email is missing. Each lead: its name (to the lead), its
	 * status, an email box with Save, and "Won't share" (the client will not give one: the reminder
	 * stops for it).
	 *
	 * - Mounted once in the signed-in layout for people in sales; on /sales pages only, and only
	 *   while leads remain.
	 * - Nothing floats over a working page (29 Dec): a small pill opens the list, the kit's Dialog.
	 *   The pill is in the Today header, and in the sidebar on the other sales pages
	 *   (`NeedsEmailPill`). A phone has no sidebar: there the pill stays at the page's foot on the
	 *   pages other than Today, and the page keeps its room (`--needs-email-space`); it keeps clear
	 *   of the outcome form, a call and the bulk bar. The toasts lift over it (`data-toast-above`).
	 * - "Won't share" is held for 8 seconds: the row says "Noted" with its own Undo (the focus goes
	 *   to it, which holds the clock), and a line in the sheet says it (round 4, ux #5). Closing
	 *   the list lets the clock run on; leaving the page sends it at once. When a noted row goes,
	 *   the focus goes to the next email box, else to Close.
	 * - After a save the focus goes to the next lead's email box, else to Close. Enter while a save
	 *   is in flight does nothing.
	 * - Read again on a `sales_today` live hint (an email added anywhere, a status changed).
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { tick, untrack } from 'svelte';
	import { api, postJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { EMAIL_INVALID, cleanEmail } from '../email-rule';
	import LeadStatus from '../people/table/LeadStatus.svelte';
	import { refusalSentence } from '../people/table/query';
	import NeedsEmailPill from './NeedsEmailPill.svelte';
	import { headline, moreText, onSalesPage, putBack, without, type NeedsEmail, type NeedsEmailItem } from './needs-email';
	import { pills } from './pills.svelte';

	let list = $state<NeedsEmail>({ total: 0, people: [] });
	let typed = $state<Record<string, string>>({});
	let busy = $state<string | null>(null);
	let rowError = $state<Record<string, string>>({});
	let closeBtn: HTMLButtonElement | undefined = $state();
	/** What the list last said, in its own status line (round 4, ux #5). */
	let said = $state('');

	const path = $derived(page.url.pathname);
	const here = $derived(onSalesPage(path));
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
			list = body;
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
	let phone = $state(browser && window.matchMedia('(max-width: 767px)').matches);
	$effect(() => {
		if (!browser) return;
		const q = window.matchMedia('(max-width: 767px)');
		const set = () => (phone = q.matches);
		q.addEventListener('change', set);
		return () => q.removeEventListener('change', set);
	});
	// The next page closes the list: it never stands over another page's work.
	$effect(() => {
		void path;
		untrack(() => (pills.open = false));
	});
	// What the pill says: a lead noted as "won't share" is not counted while it is held.
	$effect(() => {
		pills.emails = shown ? list.total - Object.keys(noted).length : 0;
		return () => (pills.emails = 0);
	});
	$effect(() => {
		pills.today = path === '/sales/today';
	});
	const floating = $derived(phone && shown && path !== '/sales/today');

	/** A lead left the list: the focus goes to the next one's email box, else to Close. */
	async function left(id: string) {
		const next = nextBox(id);
		list = without(list, id);
		await tick();
		focusOn(next);
	}

	/** The pill's height and its gap on `<html>` (`--needs-email-space`), so a phone's page keeps
	 *  that much room at its foot. */
	function room(node: HTMLElement) {
		const root = document.documentElement;
		const write = () => {
			const h = Math.ceil(node.getBoundingClientRect().height);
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

	/** The focus to the next email box, else to Close (round 4, ux #5). */
	function focusOn(next: string | null) {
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
			said = `Email added for ${name}.`;
			await left(id);
			toast(`Email added for ${name}`);
			loadSoon();
		} catch {
			rowError = { ...rowError, [id]: 'We could not reach the server. Try again.' };
		} finally {
			busy = null;
		}
	}

	// "Won't share" is held for its row's Undo and sent when its 8 seconds run out; leaving the page
	// sends it at once. The row's Undo stands the clock still while it has the focus.
	const HOLD_MS = 8000;
	interface Held {
		item: NeedsEmailItem;
		index: number;
		name: string;
		left: number;
		since: number;
		timer?: ReturnType<typeof setTimeout>;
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
		if (!h.timer) return;
		clearTimeout(h.timer);
		h.timer = undefined;
		h.left = Math.max(1000, h.left - (Date.now() - h.since));
	}
	function resumeHold(id: string) {
		const h = held.get(id);
		if (!h) return;
		h.paused = false;
		runHold(id);
	}
	// A closed list takes its Undo with it: the clock runs on.
	$effect(() => {
		if (!pills.open) for (const id of held.keys()) resumeHold(id);
	});
	/** The leads noted as "won't share", still in their place with Undo. */
	let noted = $state<Record<string, string>>({});
	const unnoted = (id: string) => Object.fromEntries(Object.entries(noted).filter(([k]) => k !== id));

	async function wontShare(id: string, name: string) {
		const index = list.people.findIndex((p) => p.id === id);
		if (index < 0 || held.has(id)) return;
		held.set(id, { item: list.people[index], index, name, left: HOLD_MS, since: Date.now(), paused: false });
		runHold(id);
		noted = { ...noted, [id]: name };
		said = `Noted: ${name} won't share an email. Undo is beside it.`;
		await tick();
		// Its own Undo, in its place (round 4, ux #5: the focus fell out of the sheet).
		(document.querySelector(`[data-person="${id}"] [data-testid="needs-email-noted-undo"]`) as HTMLElement | null)?.focus();
	}

	/** The row's Undo: the lead comes back as it was, and nothing is sent. */
	function undoInRow(id: string) {
		const h = held.get(id);
		if (!h) return;
		clearTimeout(h.timer);
		held.delete(id);
		noted = unnoted(id);
		list = putBack(list, h.item, h.index);
		said = `${h.name} is back in the list.`;
		void tick().then(() => document.getElementById(`needs-email-${id}`)?.focus());
	}

	async function sendWont(id: string, leaving = false) {
		const h = held.get(id);
		if (!h) return;
		clearTimeout(h.timer);
		held.delete(id);
		// The row goes: a focus on its Undo goes on to the next email box, else to Close.
		const row = document.querySelector(`[data-person="${id}"]`);
		const focused = !!row && row.contains(document.activeElement);
		const next = nextBox(id);
		noted = unnoted(id);
		list = without(list, id);
		if (focused) void tick().then(() => focusOn(next));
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

{#snippet rows()}
	<ul id="needs-email-list" class="list" data-testid="needs-email-list">
		{#each list.people as p (p.id)}
			<li class="row" data-testid="needs-email-row" data-person={p.id}>
				{#if noted[p.id]}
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
	<!-- What was just done, read out; always there, so its change is heard. -->
	<p class="sr-only" role="status" data-testid="needs-email-said">{said}</p>
{/snippet}

{#if floating}
	<div class="needs-email" use:room data-toast-above="" data-testid="needs-email">
		<NeedsEmailPill />
	</div>
{/if}
{#if shown}
	<Dialog bind:open={pills.open} title={headline(list.total)} class="needs-email-sheet">
		{@render rows()}
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" bind:this={closeBtn} onclick={() => (pills.open = false)} data-testid="needs-email-close">Close</button>
		</div>
	</Dialog>
{/if}

<style>
	/* A phone's foot, over its bottom bar (and the "not logged yet" banner while it shows). */
	.needs-email {
		position: fixed;
		left: calc(var(--page-left) + var(--space-4));
		bottom: calc(var(--page-bottom, 0px) + var(--space-4) + var(--wrapup-space, 0px));
		z-index: calc(var(--z-panel) - 10);
		border-radius: var(--radius-input);
		box-shadow: var(--shadow-float);
	}
	:global(html:has([data-testid='outcome-form'])) .needs-email,
	:global(html[data-call-dock]) .needs-email,
	:global(html[data-call-card]) .needs-email,
	:global(html:has([data-testid='incoming-card'])) .needs-email,
	:global(html:has([data-testid='bulk-bar'])) .needs-email {
		display: none;
	}
	/* The focus ring of the first and last boxes stays inside the scroller (round 3, ui #7: it was
	   clipped): room inside, given back outside. */
	.list {
		display: grid;
		margin: calc(-1 * var(--space-1));
		padding: var(--space-1);
		list-style: none;
		border-top: 1px solid var(--border);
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
</style>
