<script lang="ts">
	/**
	 * The rows the import would not decide by itself, one at a time, with both sides shown and
	 * the choices that fit. A decision is saved at once; the page then shows the next row.
	 */
	import { invalidateAll } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { closeSafe, decideRow, refusal } from './api';
	import { marketLabel, type Market } from '../market';
	import { closeSafeText, decisionLabel, isMainChoice, mergeMarketLine, n } from './counts';
	import type { Decision, ReviewItem } from './types';

	let { importId, items, open, safeCount = 0, market = null }: {
		importId: string;
		/** The first rows waiting (the queue is read from the start each time). */
		items: ReviewItem[];
		/** How many rows wait in all. */
		open: number;
		/** Rows "Close safe conflicts" would close now. */
		safeCount?: number;
		/** The market of the import's list. */
		market?: Market | null;
	} = $props();

	let busy = $state(false);
	let message = $state('');
	const item = $derived(items[0]);

	async function decide(d: Decision) {
		if (busy || !item) return;
		busy = true;
		message = '';
		try {
			const res = await decideRow(fetch, importId, item.n, d);
			if (res.ok) await invalidateAll();
			else {
				message = await refusal(res);
				if (res.status === 409 || res.status === 404) await invalidateAll();
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}

	async function closeAllSafe() {
		if (busy || safeCount <= 0) return;
		const ok = await confirmAction({
			title: `Close ${safeCount === 1 ? '1 safe conflict' : `${n(safeCount)} safe conflicts`}?`,
			body: closeSafeText(safeCount),
			confirmLabel: 'Close them'
		});
		if (!ok) return;
		busy = true;
		message = '';
		try {
			const res = await closeSafe(fetch, importId);
			if (res.ok) {
				const r = (await res.json()) as { closed: number };
				toast(`Closed ${r.closed === 1 ? '1 row' : `${n(r.closed)} rows`}.`);
				await invalidateAll();
			} else {
				message = await refusal(res);
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}

	const row = (label: string, value: string | null | undefined) => ({ label, value: value || '' });
	const incoming = $derived(
		item
			? [
					row('Name', item.incoming.name),
					row('Job title', item.incoming.job_title),
					row('Company', item.incoming.company_name),
					row('Email', item.incoming.email ?? item.incoming.raw_email),
					row('Phone', item.incoming.phone ?? item.incoming.corporate_phone ?? item.incoming.raw_phone),
					row('Status', item.incoming.status),
					row('Remarks', item.incoming.remarks)
				].filter((r) => r.value)
			: []
	);
</script>

{#if item}
	<section class="review" aria-labelledby="review-h" data-testid="review-queue">
		<div class="head">
			<h2 id="review-h">{n(open)} {open === 1 ? 'row needs' : 'rows need'} a decision</h2>
			{#if safeCount > 0}
				<button
					type="button"
					class="btn quiet"
					aria-disabled={busy ? 'true' : undefined}
					onclick={closeAllSafe}
					data-testid="review-close-safe">Close {n(safeCount)} safe {safeCount === 1 ? 'conflict' : 'conflicts'}</button
				>
			{/if}
		</div>
		<p class="why" data-testid="review-reason">{item.reason_words}</p>
		<div class="sides">
			<div class="side" data-testid="review-incoming">
				<h3>In the file (row {item.n})</h3>
				{#if market}<p class="mkt" data-testid="review-list-market">This list: {marketLabel(market)}</p>{/if}
				<dl>
					{#each incoming as r (r.label)}
						<dt>{r.label}</dt>
						<dd>{r.value}</dd>
					{/each}
				</dl>
			</div>
			{#each item.matches as m (m.id)}
				<div class="side" data-testid="review-match">
					<h3>Already here</h3>
					{#if m.market}
						{@const line = mergeMarketLine(market, m.market)}
						<p class="mkt" data-testid="review-lead-market">{line.lead}{#if line.keeps}. <strong>{line.keeps}</strong>{/if}</p>
					{/if}
					<dl>
						<dt>Name</dt>
						<dd><a href={`/sales/people/${m.id}`}>{m.name}</a></dd>
						{#if m.company_name}<dt>Company</dt><dd>{m.company_name}</dd>{/if}
						{#if m.email}<dt>Email</dt><dd>{m.email}</dd>{/if}
						{#if m.phone}<dt>Phone</dt><dd>{m.phone}</dd>{/if}
						<dt>Status</dt>
						<dd>{m.status}</dd>
					</dl>
				</div>
			{/each}
		</div>
		<FormMessage {message} />
		<div class="choices">
			{#each item.choices as d (d)}
				<button
					type="button"
					class={isMainChoice(d, item) ? 'btn' : 'btn quiet'}
					aria-disabled={busy ? 'true' : undefined}
					onclick={() => decide(d)}
					data-testid={`review-${d}`}>{decisionLabel(d, item)}</button
				>
			{/each}
		</div>
	</section>
{/if}

<style>
	.review {
		display: grid;
		gap: var(--space-3);
		margin-bottom: var(--space-6);
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	h2,
	h3 {
		margin: 0;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.why {
		margin: 0;
		color: var(--text-2);
	}
	.mkt {
		margin: var(--space-1) 0 0;
		color: var(--text-2);
	}
	.sides {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr));
	}
	dl {
		display: grid;
		grid-template-columns: max-content 1fr;
		gap: var(--space-1) var(--space-3);
		margin: var(--space-2) 0 0;
	}
	dt {
		color: var(--text-2);
	}
	dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.choices {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
