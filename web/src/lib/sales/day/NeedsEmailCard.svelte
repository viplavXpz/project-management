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
	 *   ("Hide"). The choice holds for the session and the day: tomorrow the card is back.
	 * - It keeps clear of the outcome form (hidden while one is open, so its Save is never under the
	 *   card), a call (the call card, an incoming call, the calling layout's dock), the table's bulk
	 *   bar, the not-logged-call banner (it stands above it), toasts and dialogs (they are above it).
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
	import { cleanEmail } from '../email-rule';
	import LeadStatus from '../people/table/LeadStatus.svelte';
	import { refusalSentence } from '../people/table/query';
	import { repZone } from '../rep-zone';
	import { wrapUp } from '../wrapup.svelte';
	import { headline, keepMode, moreText, onSalesPage, pillText, readMode, without, type Mode, type NeedsEmail } from './needs-email';

	let list = $state<NeedsEmail>({ total: 0, people: [] });
	let mode = $state<Mode>('card');
	let typed = $state<Record<string, string>>({});
	let busy = $state<string | null>(null);
	let rowError = $state<Record<string, string>>({});
	let toggle: HTMLButtonElement | undefined = $state();

	const here = $derived(onSalesPage(page.url.pathname));
	const day = $derived(repZone.today());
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
	// The choice of the day (a new day brings the card back).
	$effect(() => {
		if (browser) mode = readMode(day);
	});

	function setMode(m: Mode) {
		mode = m;
		keepMode(m, day);
		void tick().then(() => toggle?.focus());
	}

	async function save(id: string, name: string) {
		const email = cleanEmail(typed[id]);
		if (!email) {
			rowError = { ...rowError, [id]: 'Type a full email address, like name@company.com.' };
			return;
		}
		busy = id;
		try {
			const res = await postJson(fetch, `/api/sales/people/${id}/email`, { email });
			if (!res.ok) {
				rowError = { ...rowError, [id]: refusalSentence(await res.json().catch(() => null)) };
				return;
			}
			list = without(list, id);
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
				rowError = { ...rowError, [id]: refusalSentence(await res.json().catch(() => null)) };
				return;
			}
			list = without(list, id);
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
			void save(id, name);
		}
	}
</script>

{#if shown}
	<section class="needs-email" class:open={mode === 'open'} class:folded={mode === 'folded'} class:lifted={!!wrapUp.pending} aria-labelledby="needs-email-h" data-testid="needs-email">
		{#if mode === 'folded'}
			<h2 id="needs-email-h" class="sr-only">{headline(list.total)}</h2>
			<button type="button" class="btn quiet small pill" bind:this={toggle} aria-expanded="false" onclick={() => setMode('card')} data-testid="needs-email-pill">
				<Icon path={MAIL} />
				{pillText(list.total)}
			</button>
		{:else}
			<div class="head">
				<Icon path={MAIL} />
				<h2 id="needs-email-h">{headline(list.total)}</h2>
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
							{#if p.company_name}<p class="company">{p.company_name}</p>{/if}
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
								<button type="button" class="btn quiet small" aria-disabled={busy === p.id ? 'true' : undefined} onclick={() => busy !== p.id && save(p.id, p.name)} data-testid="needs-email-save">Save</button>
							</div>
							{#if rowError[p.id]}<p class="err" id="needs-email-err-{p.id}" role="alert">{rowError[p.id]}</p>{/if}
							<button type="button" class="btn text small wont" aria-disabled={busy === p.id ? 'true' : undefined} onclick={() => busy !== p.id && wontShare(p.id, p.name)} data-testid="needs-email-wont-share">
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
		bottom: calc(var(--page-bottom, 0px) + var(--space-4));
		z-index: calc(var(--z-panel) - 10);
		width: min(22rem, calc(100vw - var(--page-left) - 2 * var(--space-4)));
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
	/* Above the "Your call is not logged yet" banner while it shows. */
	.needs-email.lifted {
		bottom: calc(var(--page-bottom, 0px) + var(--space-4) + 3.5rem);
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
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 32px;
	}
	h2 {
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
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
		max-height: min(50vh, 26rem);
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.row {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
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
	.add {
		display: flex;
		gap: var(--space-2);
	}
	.add input {
		flex: 1 1 auto;
		min-width: 0;
	}
	.wont {
		justify-self: start;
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
		.list {
			max-height: min(45vh, 22rem);
		}
	}
</style>
