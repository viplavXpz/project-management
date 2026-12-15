<!--
	A list of notices (Plan 7 D20): newest first, unread ones marked with a word as well as a dot.
	Every notice is a link through /n/{id}, which opens the target and marks the notice read.
	With `group`, consecutive notices sharing a batch key fold into one entry ("3 updates").
-->
<script lang="ts">
	import { ago, categoryLabel } from './labels';
	import type { NoticeItem } from './types';

	let {
		items,
		group = false,
		compact = false,
		boxed = false,
		now = new Date(),
		zone,
		onopen
	}: {
		items: NoticeItem[];
		group?: boolean;
		compact?: boolean;
		/** A box (surface, edge, rounded) like the other lists: for the page, not the bell's panel. */
		boxed?: boolean;
		now?: Date;
		/** The person's IANA zone, for dates older than a day. */
		zone?: string;
		/** Called when a notice is followed (the bell closes its panel). */
		onopen?: () => void;
	} = $props();

	interface Entry {
		head: NoticeItem;
		rest: NoticeItem[];
	}

	const entries = $derived.by<Entry[]>(() => {
		if (!group) return items.map((head) => ({ head, rest: [] }));
		const out: Entry[] = [];
		for (const n of items) {
			const last = out[out.length - 1];
			if (n.batch_key && last && last.head.batch_key === n.batch_key) last.rest.push(n);
			else out.push({ head: n, rest: [] });
		}
		return out;
	});
</script>

{#snippet notice(n: NoticeItem)}
	<a class="notice" class:unread={!n.read} href={`/n/${n.id}`} onclick={() => onopen?.()}>
		<span class="dot" aria-hidden="true"></span>
		<span class="text">
			<span class="title">
				{#if !n.read}<span class="sr-only">Unread: </span>{/if}{n.title}
			</span>
			{#if n.body && !compact}<span class="body">{n.body}</span>{/if}
			<span class="meta muted">{categoryLabel(n.category)}, {ago(n.created_at, now, zone)}</span>
		</span>
	</a>
{/snippet}

<ul class="notices" class:compact class:boxed>
	{#each entries as e (e.head.id)}
		<li>
			{@render notice(e.head)}
			{#if e.rest.length > 0}
				<details class="batch">
					<summary class="more muted">and {e.rest.length} more like this</summary>
					<ul class="notices inner">
						{#each e.rest as r (r.id)}
							<li>{@render notice(r)}</li>
						{/each}
					</ul>
				</details>
			{/if}
		</li>
	{/each}
</ul>

<style>
	.notices {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
	}
	.boxed {
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		overflow: clip;
	}
	.notices > li {
		border-bottom: 1px solid var(--border);
	}
	.notices > li:last-child {
		border-bottom: none;
	}
	.notice {
		display: flex;
		gap: var(--space-3);
		align-items: flex-start;
		min-height: var(--row);
		padding: var(--space-3) var(--space-2);
		color: var(--text);
		text-decoration: none;
	}
	.notice:hover {
		background: var(--surface-1);
	}
	.dot {
		flex: none;
		width: 8px;
		height: 8px;
		margin-top: 0.5rem;
		border-radius: 50%;
		background: transparent;
	}
	.unread .dot {
		background: var(--text-strong);
	}
	.title {
		font: var(--t-body);
		color: var(--text);
	}
	.unread .title {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.text {
		display: flex;
		flex-direction: column;
		min-width: 0;
		gap: 2px;
	}
	.title,
	.body {
		overflow-wrap: anywhere;
	}
	.meta,
	.more {
		font: var(--t-label);
		font-weight: 400;
	}
	.batch summary {
		cursor: pointer;
		min-height: var(--hit);
		display: flex;
		align-items: center;
	}
	.more {
		padding: 0 var(--space-2) 0 calc(8px + var(--space-3) + var(--space-2));
	}
	.inner {
		padding-left: var(--space-4);
	}
</style>
