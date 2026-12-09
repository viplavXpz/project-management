<script lang="ts">
	/**
	 * The rows the import would not decide by itself, one at a time, with both sides shown and
	 * the choices that fit. A decision is saved at once; the page then shows the next row.
	 */
	import { invalidateAll } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { decideRow, refusal } from './api';
	import { n } from './counts';
	import type { Decision, ReviewItem } from './types';

	let { importId, items, open }: {
		importId: string;
		/** The first rows waiting (the queue is read from the start each time). */
		items: ReviewItem[];
		/** How many rows wait in all. */
		open: number;
	} = $props();

	let busy = $state(false);
	let message = $state('');
	const item = $derived(items[0]);

	const LABEL: Record<Decision, string> = {
		merge: 'Merge into this person',
		create: 'Add as a new person',
		mark_repeat: 'They are the same: mark the newer as a repeat',
		skip: 'Leave this row out'
	};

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

	const row = (label: string, value: string | null | undefined) => ({ label, value: value || '' });
	const incoming = $derived(
		item
			? [
					row('Name', item.incoming.name),
					row('Job title', item.incoming.job_title),
					row('Company', item.incoming.company_name),
					row('Email', item.incoming.email),
					row('Phone', item.incoming.phone ?? item.incoming.corporate_phone ?? item.incoming.raw_phone),
					row('Status', item.incoming.status),
					row('Remarks', item.incoming.remarks)
				].filter((r) => r.value)
			: []
	);
</script>

{#if item}
	<section class="review" aria-labelledby="review-h" data-testid="review-queue">
		<h2 id="review-h">{n(open)} {open === 1 ? 'row needs' : 'rows need'} a decision</h2>
		<p class="why" data-testid="review-reason">{item.reason_words}</p>
		<div class="sides">
			<div class="side" data-testid="review-incoming">
				<h3>In the file (row {item.n})</h3>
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
					class={d === 'merge' || (d === 'create' && !item.choices.includes('merge')) ? 'btn' : 'btn quiet'}
					aria-disabled={busy ? 'true' : undefined}
					onclick={() => decide(d)}
					data-testid={`review-${d}`}>{LABEL[d]}</button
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
	.why {
		margin: 0;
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
