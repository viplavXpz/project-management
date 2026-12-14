<script lang="ts">
	/**
	 * The calling layout's queue (UI redesign, Part 4): Today's list as a 280 px column, the open
	 * lead marked (`aria-current`), the leads called today ticked, "4 of 14". It draws what it is
	 * given and knows nothing of where it is mounted: the rows and the open lead come in as props
	 * (`queue-feed.svelte.ts` reads them), links are made by `hrefOf`, the fold button calls
	 * `onfold`. Folded, it is a 44 px rail with the button that opens it again.
	 *
	 * Under it: "This lead is no longer in today's list." when the open lead left the list, and
	 * "That was the last one for today." with the way back to Today when nobody else waits.
	 *
	 * The column runs to the foot of the window; `foot` (the host's) is pinned to its bottom and the
	 * list scrolls above it (R44: the call card's dock and the phone-offline choice).
	 */
	import type { Snippet } from 'svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { CHECK, SIDEBAR_FOLD, SIDEBAR_OPEN } from '$lib/ui/icons';
	import { countLine, finished, position, type QueueRow } from './calling-queue';

	let {
		rows,
		current,
		waiting = null,
		ready = true,
		failed = false,
		folded = false,
		onfold,
		hrefOf,
		backHref = '/sales/today',
		foot
	}: {
		rows: QueueRow[];
		/** The open lead's id. */
		current: string;
		/** The lead whose call has no outcome saved yet: its row says so. */
		waiting?: string | null;
		/** The first read is in (until then the rows are not drawn). */
		ready?: boolean;
		/** The last read failed: the rows shown are kept, a line says so. */
		failed?: boolean;
		folded?: boolean;
		/** The fold button: true folds the column, false opens it. */
		onfold: (folded: boolean) => void;
		/** A row's link (the lead in the calling layout). */
		hrefOf: (id: string) => string;
		/** Back to Today, after the last one. */
		backHref?: string;
		/** Pinned to the column's foot, under the list. */
		foot?: Snippet;
	} = $props();

	const at = $derived(position(rows, current));
	const count = $derived(countLine(at));
	const gone = $derived(ready && at.index === 0);
	const over = $derived(ready && finished(rows, current));

	// Folding swaps one button for the other: the focus goes to the one that replaced it.
	let openButton = $state<HTMLButtonElement>();
	let foldButton = $state<HTMLButtonElement>();
	let refocus = false;
	function toggle(next: boolean) {
		refocus = true;
		onfold(next);
	}
	$effect(() => {
		const target = folded ? openButton : foldButton;
		if (!refocus || !target) return;
		refocus = false;
		target.focus();
	});

	// The open lead is scrolled to the middle of the list (inside the list only, never the page).
	let listEl: HTMLElement | undefined = $state();
	$effect(() => {
		void current;
		if (!ready || !listEl) return;
		const row = listEl.querySelector<HTMLElement>('[aria-current="true"]');
		if (!row) return;
		const l = listEl.getBoundingClientRect();
		const r = row.getBoundingClientRect();
		listEl.scrollTop += r.top - l.top - (l.height - r.height) / 2;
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

{#if folded}
	<div class="rail" data-testid="queue-rail">
		<Tooltip text="Show today's queue" side="right" delay={200} triggerProps={{ onclick: () => toggle(false) }}>
			{#snippet children({ props })}
				<button {...props} bind:this={openButton} type="button" class="btn icon" aria-label="Show today's queue" aria-expanded="false" data-testid="queue-open">
					<Icon path={SIDEBAR_OPEN} />
				</button>
			{/snippet}
		</Tooltip>
	</div>
{:else}
	<nav class="queue" aria-labelledby="queue-h" data-testid="queue-column">
		<div class="head">
			<h2 id="queue-h">Today's queue</h2>
			<Tooltip text="Hide today's queue" side="bottom" delay={200} triggerProps={{ onclick: () => toggle(true) }}>
				{#snippet children({ props })}
					<button {...props} bind:this={foldButton} type="button" class="btn icon" aria-label="Hide today's queue" aria-expanded="true" data-testid="queue-fold">
						<Icon path={SIDEBAR_FOLD} />
					</button>
				{/snippet}
			</Tooltip>
		</div>
		{#if count}<p class="count" data-testid="queue-count">{count}</p>{/if}
		{#if gone}<p class="note" data-testid="queue-gone">This lead is no longer in today's list.</p>{/if}
		{#if over}
			<div class="note last" data-testid="queue-last">
				<p>That was the last one for today.</p>
				<a class="btn quiet" href={backHref}>Back to Today</a>
			</div>
		{/if}
		{#if failed}<p class="note" data-testid="queue-failed">Today's list could not be read again. It is as it was.</p>{/if}
		<div class="list" bind:this={listEl}>
		{#if !ready}
			<p class="note">Reading today's list…</p>
		{:else}
			{#each groups as g, gi (gi)}
				<h3 class="section">{g.section}</h3>
				<ol class="rows">
					{#each g.rows as r (r.id)}
						<li>
							<a
								href={hrefOf(r.id)}
								class="row"
								class:done={r.done}
								aria-current={r.id === current ? 'true' : undefined}
								data-testid="queue-row"
								data-id={r.id}
								data-done={r.done ? 'true' : 'false'}
							>
								<span class="mark" aria-hidden="true">{#if r.done}<Icon path={CHECK} size={16} />{/if}</span>
								<span class="text">
									<span class="name">{r.name}</span>
									{#if r.company}<span class="company">{r.company}</span>{/if}
									{#if r.id === waiting}<span class="waiting">No outcome yet</span>{/if}
								</span>
								{#if r.done}<span class="sr-only">, called</span>{/if}
							</a>
						</li>
					{/each}
				</ol>
			{/each}
		{/if}
		</div>
		{#if foot}<div class="foot">{@render foot()}</div>{/if}
	</nav>
{/if}

<style>
	/* Sticky at the page's own top gap, down to the window's foot (the foot is pinned there). */
	.queue,
	.rail {
		position: sticky;
		top: calc(var(--top) + var(--space-5));
	}
	.queue {
		display: flex;
		flex-direction: column;
		height: calc(100dvh - var(--top) - var(--space-5) - var(--space-4) - var(--bottom-bar-space));
		width: 280px;
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.rail {
		width: var(--hit);
	}
	.list {
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.foot {
		flex: none;
		display: grid;
		gap: var(--space-2);
	}
	.foot:empty {
		display: none;
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	h2 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.count,
	.note p,
	.note {
		margin: 0;
		color: var(--text-2);
	}
	.count {
		font: var(--t-label);
		margin-bottom: var(--space-2);
	}
	.note {
		margin: var(--space-2) 0;
	}
	.last {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	.section {
		margin: var(--space-3) 0 var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	.rows {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: var(--space-1) var(--space-2);
		border-radius: var(--radius-input);
		border-left: 2px solid transparent;
		color: var(--text-strong);
		text-decoration: none;
	}
	.row:hover {
		background: var(--surface-2);
	}
	.row[aria-current='true'] {
		background: var(--surface-3);
		border-left-color: var(--text-strong);
	}
	.mark {
		flex: none;
		display: inline-flex;
		width: 16px;
		color: var(--text-2);
	}
	.text {
		display: grid;
		flex: 1 1 auto;
		min-width: 0;
	}
	/* Why the lead is due and when ("11:30 am", "try 2 of 5"), at the right of the row. */
	.reason {
		flex: none;
		max-width: 6.5rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.name,
	.company {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.name {
		font: var(--t-strong);
	}
	.done .name {
		font-weight: 400;
		color: var(--text-2);
	}
	.company,
	.waiting {
		font: var(--t-label);
		color: var(--text-2);
	}
	.waiting {
		color: var(--text-strong);
	}
</style>
