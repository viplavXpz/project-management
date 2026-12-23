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
	 * - On a phone it starts as the pill (UI audit, 23 Dec: the one line lay over a row and its Call
	 *   all the time), and the open list is a bottom sheet over a backdrop, its leads in ruled rows.
	 * - After a save or "won't share" the focus goes to the next lead's email box, else the heading.
	 *   Enter while a save is in flight does nothing.
	 * - Read again on a `sales_today` live hint (an email added anywhere, a status changed).
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { tick } from 'svelte';
	import { api, postJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { MAIL } from '$lib/ui/icons';
	import { toast } from '$lib/ui/toast.svelte';
	import { EMAIL_INVALID, cleanEmail } from '../email-rule';
	import LeadStatus from '../people/table/LeadStatus.svelte';
	import { refusalSentence } from '../people/table/query';
	import { repZone } from '../rep-zone';
	import { headline, keepMode, moreText, nextFocus, onSalesPage, pillText, readMode, startMode, without, type Mode, type NeedsEmail } from './needs-email';

	let list = $state<NeedsEmail>({ total: 0, people: [] });
	let mode = $state<Mode>('card');
	let typed = $state<Record<string, string>>({});
	let busy = $state<string | null>(null);
	let rowError = $state<Record<string, string>>({});
	let toggle: HTMLButtonElement | undefined = $state();
	let heading: HTMLElement | undefined = $state();
	/** Now, read again each minute and when the window comes back, so a new day is seen. */
	let clock = $state(Date.now());

	const path = $derived(page.url.pathname);
	const here = $derived(onSalesPage(path));
	const day = $derived(repZone.today(new Date(clock)));
	const shown = $derived(here && list.total > 0);

	let seq = 0;
	async function load() {
		const mine = ++seq;
		try {
			const res = await api(fetch, '/api/sales/me/needs-email');
			if (!res.ok || mine !== seq) return;
			list = (await res.json()) as NeedsEmail;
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
	$effect(() => {
		if (!browser) return;
		// Each page and day starts afresh (a pill on a phone, else the one line) unless a choice was
		// made on this very page; what it starts as is kept, so a fold elsewhere is forgotten.
		const m = readMode(day, path, startMode(phone));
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
		// the card's resting room only, so a table fitted to the window does not shrink under it.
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
			await left(id);
			toast(`Email added for ${name}`);
			loadSoon();
		} catch {
			rowError = { ...rowError, [id]: 'We could not reach the server. Try again.' };
		} finally {
			busy = null;
		}
	}

	async function wontShare(id: string, name: string) {
		busy = id;
		try {
			const res = await postJson(fetch, `/api/sales/people/${id}/email-wont-share`, {});
			if (!res.ok) {
				const body = (await res.json().catch(() => null)) as { code?: string } | null;
				// The lead no longer needs one (an email added, or its status moved on elsewhere): it
				// simply leaves the card.
				if (res.status === 409 && body?.code === 'not_needed') {
					await left(id);
					loadSoon();
					return;
				}
				rowError = { ...rowError, [id]: refusalSentence(body) };
				return;
			}
			await left(id);
			toast(`Noted: ${name} won't share an email`);
			loadSoon();
		} catch {
			rowError = { ...rowError, [id]: 'We could not reach the server. Try again.' };
		} finally {
			busy = null;
		}
	}

	function onkey(e: KeyboardEvent, id: string, name: string) {
		if (e.key === 'Enter') {
			e.preventDefault();
			if (busy) return;
			void save(id, name);
		}
	}
</script>

{#if shown}
	{#if mode === 'open' && phone}
		<!-- The open list is a sheet on a phone: the page behind is dimmed, a tap on it folds the list. -->
		<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
		<div class="backdrop" aria-hidden="true" onclick={() => setMode('card')}></div>
	{/if}
	<section class="needs-email" class:open={mode === 'open'} class:folded={mode === 'folded'} aria-labelledby="needs-email-h" use:room data-testid="needs-email">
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
					<button type="button" class="btn quiet small" bind:this={toggle} aria-expanded={mode === 'open'} aria-controls="needs-email-list" onclick={() => setMode(mode === 'open' ? 'card' : 'open')} data-testid="needs-email-show">
						{mode === 'open' ? 'Less' : 'Show'}
					</button>
					<button type="button" class="btn quiet small" onclick={() => setMode('folded')} data-testid="needs-email-hide">Hide</button>
				</div>
			</div>
			{#if mode === 'open'}
				<ul id="needs-email-list" class="list" data-testid="needs-email-list">
					{#each list.people as p (p.id)}
						<li class="row" data-testid="needs-email-row" data-person={p.id}>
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
						</li>
					{/each}
				</ul>
				{#if moreText(list.people.length, list.total)}<p class="more">{moreText(list.people.length, list.total)}</p>{/if}
			{/if}
		{/if}
	</section>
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
	.pill {
		gap: var(--space-2);
		background: var(--surface-2);
		border: 1px solid var(--control-line);
		box-shadow: var(--shadow-float);
	}
	.list {
		display: grid;
		margin: 0;
		padding: 0;
		list-style: none;
		max-height: min(50vh, 26rem);
		overflow-y: auto;
		overscroll-behavior: contain;
		border-top: 1px solid var(--border);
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
	/* The text button's words line up with the email box above it. */
	.wont {
		justify-self: start;
		padding-inline: 0;
	}
	.backdrop {
		position: fixed;
		inset: 0;
		z-index: calc(var(--z-panel) - 11);
		background: var(--scrim);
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
		/* Open: a bottom sheet the width of the screen, on the bottom bar. */
		.needs-email.open {
			left: 0;
			right: 0;
			bottom: calc(var(--page-bottom, 0px) + var(--wrapup-space, 0px));
			padding: var(--space-3) var(--space-4);
			border-width: 1px 0 0;
			border-radius: var(--radius-card) var(--radius-card) 0 0;
		}
		.list {
			max-height: min(60vh, 30rem);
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
