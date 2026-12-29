<script lang="ts">
	/**
	 * Mounted once in the signed-in layout for people in sales (contract C6). The outcome form is
	 * part of the lead page, so this host keeps a "Call from my phone" outcome across a reload,
	 * tells the rep when one was never saved, and says where an outcome still waits.
	 *
	 * Review 5.3: the page jumps back to the lead only in the tab the call started in, when that
	 * tab is reloaded. Anywhere else (a typed address, a new tab, another device) a banner says
	 * "Your call to Meena Iyer is not logged yet. Log it now." and the page stays where it is.
	 * State lives in `wrapUp`.
	 *
	 * Beside the sidebar it is a pill there, not a banner over the page (29 Dec, `SidebarPills`).
 *
 * Round 7 (6.2, 6.3): the banner is not drawn while a dialog or sheet is open (it stood on the
	 * phone's outcome sheet), nor where the page says it itself (the lead page's "Wrap up the last
	 * call first", or its open outcome card: `html[data-wrapup-quiet]`). While a table's bulk bar is
	 * up on a phone it folds into a one-line "Log call" chip in the bar's top row, so the list keeps
	 * its rows.
	 */
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { toast } from '$lib/ui/toast.svelte';
	import { bulkBarUp } from '$lib/ui/table/BulkBar.svelte';
	import { pills } from '../day/pills.svelte';
	import { wrapUp } from '../wrapup.svelte';
	import { firstName } from './brief';
	import { restoreTarget } from './outcome';

	/** The tab a call was started in (`sessionStorage` is one tab's). */
	const TAB_KEY = 'xp.wrapup.tab';
	const idOf = (p: { personId: string; callId?: string; key?: string }) => `${p.personId}:${p.callId ?? p.key ?? ''}`;

	let ready = $state(false);
	/** A dialog or sheet is open, or the page says it itself (attributes on `<html>`). */
	let dialog = $state(false);
	let quiet = $state(false);
	let phone = $state(false);
	let restored = '';
	let reloaded = false;

	function tabStore(): Storage | null {
		try {
			return window.sessionStorage;
		} catch {
			return null;
		}
	}

	onMount(() => {
		const userId = (page.data.me as { user_id?: string } | undefined)?.user_id ?? '';
		let storage: Storage | null = null;
		try {
			storage = window.localStorage;
		} catch {
			storage = null;
		}
		const r = wrapUp.remember(storage, userId);
		if (r.expired) {
			toast(`Your call to ${r.expired.name ?? 'a person'} from your phone was never wrapped up. Add a note on their page if it matters.`, { tone: 'warning', ms: 0 });
		}
		const p = wrapUp.pending;
		restored = p ? idOf(p) : '';
		try {
			const nav = performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming | undefined;
			reloaded = nav?.type === 'reload';
		} catch {
			reloaded = false;
		}
		ready = true;
		const root = document.documentElement;
		const read = () => {
			dialog = root.hasAttribute('data-dialog-open');
			quiet = root.hasAttribute('data-wrapup-quiet');
		};
		read();
		const flags = new MutationObserver(read);
		flags.observe(root, { attributes: true, attributeFilter: ['data-dialog-open', 'data-wrapup-quiet'] });
		const q = window.matchMedia('(max-width: 767px)');
		const setPhone = () => (phone = q.matches);
		setPhone();
		q.addEventListener('change', setPhone);
		return () => {
			flags.disconnect();
			q.removeEventListener('change', setPhone);
			wrapUp.remember(null, '');
		};
	});

	// Each waiting outcome is handled once per page load: a call started here marks this tab; a
	// reload of that tab goes back to the lead.
	let taken = '';
	$effect(() => {
		const p = wrapUp.pending;
		if (!ready) return;
		if (!p) {
			taken = '';
			return;
		}
		const id = idOf(p);
		if (taken === id) return;
		taken = id;
		if (id !== restored) {
			// Started in this tab, now.
			tabStore()?.setItem(TAB_KEY, id);
			return;
		}
		const mine = tabStore()?.getItem(TAB_KEY) === id;
		const to = restoreTarget(p, page.url.pathname);
		if (to && mine && reloaded) void goto(to);
	});

	// The banner: an outcome waits and this page is not its lead (Today has its own line). Nothing
	// floats over a working page (29 Dec): beside the sidebar, the sidebar says it; only a page with
	// no sidebar (a phone, the top bar's pages) has the banner.
	const pending = $derived(wrapUp.pending);
	const leadHref = $derived(pending ? `/sales/people/${pending.personId}` : '');
	/** The banner's height and its gap on `<html>` (`--wrapup-space`), so the needs-email card in
	 *  the same corner stands above it, however many lines it takes (UI review, 23 Dec). */
	function room(node: HTMLElement) {
		const root = document.documentElement;
		const write = () => root.style.setProperty('--wrapup-space', `${Math.ceil(node.getBoundingClientRect().height) + 8}px`);
		const sizes = new ResizeObserver(write);
		sizes.observe(node);
		write();
		return {
			destroy() {
				sizes.disconnect();
				root.style.removeProperty('--wrapup-space');
			}
		};
	}
	const shown = $derived(
		ready &&
			pending !== null &&
			!quiet &&
			!page.url.pathname.startsWith(leadHref) &&
			!page.url.pathname.startsWith('/sales/today') &&
			!page.url.pathname.startsWith('/sign-in')
	);
	const floating = $derived(phone || !!page.data.topBar);
	$effect(() => {
		pills.unlogged = shown && !floating && pending ? { href: leadHref, name: pending.name ?? null } : null;
		return () => (pills.unlogged = null);
	});
	/** Folded into the phone's bulk bar (its top row has a place for it, `#bulk-chip-slot`). */
	const chip = $derived(shown && phone && bulkBarUp.phone > 0);
	/** Moves the chip into the bulk bar's slot; it goes with the bar, or by itself. */
	function intoBar(node: HTMLElement) {
		document.getElementById('bulk-chip-slot')?.append(node);
		return { destroy: () => node.remove() };
	}
</script>

{#if chip && pending}
	<a
		class="chip"
		href={leadHref}
		use:intoBar
		aria-label={pending.name ? `Log call to ${pending.name}: not logged yet` : 'Log call: a call is not logged yet'}
		data-testid="wrapup-chip">Log call</a
	>
{:else if shown && floating && pending && !dialog}
	<!-- A phone gets the short words on one 44 px line, Log it at the right (round 5, 8.12: three
	     lines, 94 px, above the bulk bar and the bottom menu). -->
	<p class="waiting" role="status" use:room data-testid="wrapup-banner">
		<span class="wide">{pending.name ? `Your call to ${pending.name} is not logged yet.` : 'A call is not logged yet.'}</span>
		<span class="narrow">{pending.name ? `Call to ${firstName(pending.name)} not logged` : 'A call is not logged'}</span>
		<!-- One span round the words: the link is a flex box, so a bare "Log it" and the span were two
		     items and the space between them was dropped ("Log itnow", round 6, 8.1). The space is
		     {' '}: Svelte drops a space at the start of an element. -->
		<a href={leadHref} data-testid="wrapup-banner-open"><span>Log it<span class="wide">{' '}now</span></span></a>
	</p>
{/if}

<style>
	/* Over the page's foot, clear of the phone's bottom bar and the call card's corner. */
	.waiting {
		position: fixed;
		left: 50%;
		bottom: calc(var(--page-bottom, 0px) + var(--space-4));
		transform: translateX(-50%);
		z-index: var(--z-popover);
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		/* Its own width, not what is left right of the middle (on a phone it was squeezed into three
		   lines, UI review 23 Dec). */
		width: max-content;
		max-width: min(36rem, calc(100vw - 2 * var(--space-4)));
		margin: 0;
		padding: var(--space-2) var(--space-4);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-card);
		background: var(--surface-2);
		color: var(--text-strong);
		box-shadow: 0 6px 24px rgb(0 0 0 / 0.4);
	}
	a {
		color: var(--text-strong);
		font: var(--t-strong);
		text-decoration: underline;
		text-underline-offset: 3px;
		min-height: 24px;
		display: inline-flex;
		align-items: center;
	}
	.narrow {
		display: none;
	}
	/* In the bulk bar's top row, between the count and "Select all": one line, cut before it wraps. */
	.chip {
		min-width: 0;
		max-width: 100%;
		min-height: var(--hit);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		display: block;
		line-height: var(--hit);
	}
	@media (max-width: 767px) {
		.waiting {
			flex-wrap: nowrap;
			width: calc(100vw - 2 * var(--space-4));
			min-height: var(--hit);
			padding-block: 0;
		}
		.wide {
			display: none;
		}
		.narrow {
			display: inline;
			flex: 1 1 auto;
			min-width: 0;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}
		a {
			flex: none;
			min-height: var(--hit);
		}
	}
</style>
