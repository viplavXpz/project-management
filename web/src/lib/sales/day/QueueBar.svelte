<script lang="ts">
	/**
	 * The calling queue as a bar across the top of the lead page (16 Dec 2026, owner's decision:
	 * the bar, so the menu keeps its words): back to Today, "Lead 3 of 14" with a progress line and
	 * how many are done ("2 done": rows of the queue, not calls, which Today, the board and My
	 * numbers count; round 7, 3.2), the whole list on demand ("All 14"), who is next, and Skip. It draws
	 * what it is given (`queue-feed.svelte.ts` reads Today), like the column it replaces.
	 *
	 * While the open lead's call waits for its outcome, Skip and the list step back: Save and next
	 * is the way on. Under it, a line when the open lead left the list, when it was the last one,
	 * or when Today could not be read again.
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { BACK, CHECK, CHEVRON_DOWN, CHEVRON_RIGHT } from '$lib/ui/icons';
	import { repZone } from '../rep-zone';
	import { finished, heldUntil, position, queueHref, type QueueRow } from './calling-queue';
	import { heldLine } from './today';

	let {
		rows,
		current,
		waiting = null,
		ready = true,
		failed = false,
		phone = false,
		backHref = '/sales/today'
	}: {
		rows: QueueRow[];
		current: string;
		/** The lead whose call has no outcome saved yet. */
		waiting?: string | null;
		ready?: boolean;
		failed?: boolean;
		/** The phone's short bar: "3 of 14 · Next: Arjun ›". */
		phone?: boolean;
		backHref?: string;
	} = $props();

	const at = $derived(position(rows, current));
	const done = $derived(rows.filter((r) => r.done).length);
	const gone = $derived(ready && at.index === 0);
	const over = $derived(ready && finished(rows, current));
	// The end while leads are held for their calling hours: who is next is only a matter of time.
	const later = $derived(ready ? heldUntil(rows, current) : null);
	const heldFrom = $derived(over ? later : null);
	const busy = $derived(waiting !== null && waiting === current);
	const progress = $derived(rows.length ? Math.round((done / rows.length) * 100) : 0);
	let listOpen = $state(false);
	// While a call card stands under the lead's header (`data-call-head`), the list opens below it,
	// so Hang up is never under the list (UI audit, 23 Dec). Measured each time it opens.
	let listGap = $state(8);
	let listMax = $state('');
	$effect(() => {
		if (!listOpen) return;
		const root = document.documentElement;
		const btn = document.querySelector<HTMLElement>('[data-testid="queue-all"]');
		if (!btn || !root.hasAttribute('data-call-card') || !root.hasAttribute('data-call-head')) {
			listGap = 8;
			listMax = '';
			return;
		}
		const css = getComputedStyle(root);
		const cardEnd = (parseFloat(css.getPropertyValue('--call-head-top')) || 0) + (parseFloat(css.getPropertyValue('--call-card-h')) || 0);
		listGap = Math.max(8, Math.round(cardEnd + 8 - btn.getBoundingClientRect().bottom));
		listMax = `max(12rem, calc(100dvh - ${Math.round(cardEnd + 24)}px))`;
	});

	/** Consecutive rows under one heading. */
	const groups = $derived.by(() => {
		const out: { section: string; rows: QueueRow[] }[] = [];
		for (const r of rows) {
			const last = out.at(-1);
			if (last && last.section === r.section) last.rows.push(r);
			else out.push({ section: r.section, rows: [r] });
		}
		return out;
	});
</script>

<nav class="qbar" class:phone aria-label="Today's queue" data-testid="queue-bar">
	<a class="back" href={backHref} data-testid="queue-back"><Icon path={BACK} size={16} />Today</a>
	{#if !ready}
		<span class="muted">Reading today's list…</span>
	{:else}
		{#if at.index > 0}
			<span class="num count" data-testid="queue-count">{phone ? '' : 'Lead '}{at.index} of {at.total}</span>
		{/if}
		{#if !phone}
			<span class="prog" role="img" aria-label="{done} of {rows.length} done"><i style:width="{progress}%"></i></span>
			<span class="num muted" data-testid="queue-done">{done} done</span>
		{/if}
		<span class="sp"></span>
		{#if !phone && !busy && rows.length > 0}
			<Popover bind:open={listOpen} label="Today's queue" align="end" titled sideOffset={listGap}>
				{#snippet trigger({ props })}
					<button {...props} type="button" class="btn quiet small" data-testid="queue-all">All {rows.length} <Icon path={CHEVRON_DOWN} size={16} /></button>
				{/snippet}
				<div class="list" style:max-height={listMax || undefined} data-testid="queue-column">
					{#each groups as g, gi (gi)}
						<h3 class="section">{g.section}</h3>
						<ol class="rows">
							{#each g.rows as r (r.id)}
								<li>
									<a
										href={queueHref(r.id)}
										class="row"
										class:done={r.done}
										class:held={r.held && !r.done}
										data-held={r.held && !r.done ? 'true' : undefined}
										aria-current={r.id === current ? 'true' : undefined}
										onclick={() => (listOpen = false)}
										data-testid="queue-row"
										data-id={r.id}
										data-done={r.done ? 'true' : 'false'}
									>
										<span class="mark" aria-hidden="true">{#if r.done}<Icon path={CHECK} size={16} />{/if}</span>
										<span class="who"><span class="name">{r.name}</span>{#if r.status}<span class="st" data-testid="queue-status"><Status kind="neutral" text={r.status} /></span>{/if}</span>
										<!-- The company and the reason share one cell, cut with "…" at its end (UI audit, 23 Dec:
										     in columns of their own they ran past the list's edge, or crushed the company to "B."). -->
										<span class="co">{#if r.id === waiting}{#if r.company}{r.company}{' · '}{/if}<span class="waiting">No outcome yet</span>{:else}{[r.company, r.reason].filter(Boolean).join(' · ')}{/if}</span>
										{#if r.done}<span class="sr-only">, called</span>{/if}
									</a>
								</li>
							{/each}
						</ol>
					{/each}
				</div>
			</Popover>
		{/if}
		{#if at.next}
			{#if phone}
				<a class="next-link" href={queueHref(at.next.id)} aria-label="Next: {at.next.name}" data-testid="queue-skip">Next: {at.next.name.split(' ')[0]} <Icon path={CHEVRON_RIGHT} size={16} /></a>
			{:else}
				<span class="next" data-testid="queue-line">Next: <b>{at.next.name}</b>{#if at.next.company}{` · ${at.next.company}`}{/if}</span>
				{#if !busy}
					<a class="btn quiet small" href={queueHref(at.next.id)} aria-label="Skip to {at.next.name}" data-testid="queue-skip">Skip <Icon path={CHEVRON_RIGHT} size={16} /></a>
				{/if}
			{/if}
		{:else if at.index > 0}
			<span class="next">{later ? 'Last one for now' : 'Last one'}</span>
		{/if}
	{/if}
</nav>
{#if gone || over || failed}
	<div class="qnote" role="status">
		{#if gone}<p data-testid="queue-gone">This lead is no longer in today's list.</p>{/if}
		{#if over && heldFrom}
			<p data-testid="queue-held">{heldLine(heldFrom, repZone.zone)} <a href={backHref}>Back to Today</a></p>
		{:else if over}<p data-testid="queue-last">That was the last one for today. <a href={backHref}>Back to Today</a></p>{/if}
		{#if failed}<p data-testid="queue-failed">Today's list could not be read again. It is as it was.</p>{/if}
	</div>
{/if}

<style>
	.qbar {
		display: flex;
		align-items: center;
		gap: 14px;
		min-height: 44px;
		padding: 0 var(--space-6);
		border-bottom: 1px solid var(--border);
		background: var(--surface-1);
		font: var(--t-label);
		color: var(--text-2);
		white-space: nowrap;
	}
	.back,
	.next-link {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-height: var(--hit-s);
		color: var(--text-strong);
		text-decoration: none;
	}
	.back:hover,
	.next-link:hover {
		text-decoration: underline;
	}
	.count {
		color: var(--text);
	}
	.muted {
		color: var(--text-2);
	}
	.prog {
		width: 110px;
		height: 4px;
		border-radius: 2px;
		background: var(--surface-3);
		overflow: hidden;
	}
	.prog i {
		display: block;
		height: 100%;
		background: var(--text-strong);
	}
	.sp {
		flex: 1;
	}
	.next {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.next b {
		color: var(--text-strong);
	}
	.qbar :global(.btn.small) {
		gap: var(--space-1);
	}
	/* The list stands in a popover outside the bar, so it says nowrap itself: each row is one line
	   and its parts are cut with "…" (a long name or company wrapped word by word and made the
	   current row taller than the list, UI review 23 Dec). */
	.list {
		width: min(22rem, 80vw);
		max-height: min(60vh, 32rem);
		overflow-y: auto;
		overscroll-behavior: contain;
		white-space: nowrap;
	}
	.section {
		margin: var(--space-2) 0 var(--space-1);
		font: var(--t-tiny);
		color: var(--text-2);
		text-transform: uppercase;
		letter-spacing: 0.04em;
	}
	.rows {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	/* The company keeps a readable width of its own (UI audit, 23 Dec: "B."); the name and the
	   reason give way first. */
	.row {
		display: grid;
		grid-template-columns: 18px minmax(0, max-content) minmax(7rem, 1fr);
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: 0 var(--space-2);
		border-radius: var(--radius-s);
		color: var(--text-strong);
		text-decoration: none;
		font: var(--t-label);
	}
	.row:hover {
		background: var(--surface-2);
	}
	.row[aria-current='true'] {
		background: var(--surface-3);
	}
	.row.held .name,
	.row.done .name {
		color: var(--text-2);
	}
	.mark {
		display: inline-flex;
		color: var(--success);
	}
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
	}
	/* The name and its status (23 Dec 2026): the name gives way first, the status keeps a short
	   width of its own ("Call Back", "New lead"), cut with "…" past it. */
	.who {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	.st {
		display: inline-flex;
		flex: 0 1 auto;
		min-width: 0;
		max-width: 9rem;
	}
	.co {
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		color: var(--text-2);
		font-weight: 400;
	}
	.waiting {
		color: var(--warning);
	}
	.qnote {
		padding: var(--space-2) var(--space-6) 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.qnote p {
		margin: 0;
	}
	.qbar.phone {
		gap: 10px;
		padding: 0 var(--space-4);
	}
	@media (max-width: 767px) {
		.qnote {
			padding: var(--space-2) var(--space-4) 0;
		}
	}
	.phone .next-link {
		min-height: var(--hit);
	}
	.phone .back {
		min-height: var(--hit);
	}
</style>
