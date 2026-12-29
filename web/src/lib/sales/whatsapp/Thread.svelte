<script lang="ts">
	/**
	 * The messages of one person, newest at the bottom (design §8.4): what they wrote on the left,
	 * what we sent on the right with its ticks (sent, delivered, read). A message that did not go
	 * says why and offers Retry. The list is a log, so a new message is read out.
	 */
	import { instantDay, istTime, rowDay } from '$lib/format';
	import FailedMessage from './FailedMessage.svelte';
	import { oldestFirst, ticks } from './window';
	import type { WaMessage } from './types';

	let {
		messages,
		hasMore = false,
		loadingMore = false,
		sending = false,
		onolder,
		onretry
	}: {
		/** Newest first, as the API gives them. */
		messages: WaMessage[];
		hasMore?: boolean;
		loadingMore?: boolean;
		/** A send is on its way: Retry is grey (round 6, 4.3). */
		sending?: boolean;
		onolder?: () => void;
		onretry?: (m: WaMessage) => unknown;
	} = $props();

	const rows = $derived(oldestFirst(messages));

	// The thread opens at the newest message and follows new ones, unless the rep has scrolled up
	// to read; their own send always comes into view. Older messages leave them where they were.
	let box = $state<HTMLDivElement>();
	let pinned = true;
	let lastTop = 0;
	let shownFirst: string | undefined;
	let shownLast: string | undefined;
	let heightBefore = 0;
	let topBefore = 0;

	function toEnd() {
		if (!box) return;
		box.scrollTop = box.scrollHeight;
		lastTop = box.scrollTop;
	}
	function onscroll() {
		if (!box) return;
		const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
		// Only scrolling up lets go: content that grows under a thread at its end does not.
		pinned = atEnd || (pinned && box.scrollTop >= lastTop);
		lastTop = box.scrollTop;
	}
	$effect.pre(() => {
		void rows;
		if (!box) return;
		heightBefore = box.scrollHeight;
		topBefore = box.scrollTop;
	});
	$effect(() => {
		const first = rows[0]?.id;
		const last = rows[rows.length - 1];
		if (!box) return;
		if (last && last.id !== shownLast && last.direction === 'out') pinned = true;
		if (pinned) toEnd();
		else if (first !== shownFirst) box.scrollTop = topBefore + box.scrollHeight - heightBefore;
		shownFirst = first;
		shownLast = last?.id;
	});
	// A thread drawn while hidden (or resized) has no height to scroll until it shows.
	$effect(() => {
		if (!box) return;
		const watch = new ResizeObserver(() => {
			if (pinned) toEnd();
		});
		watch.observe(box);
		return () => watch.disconnect();
	});

	function dayOf(m: WaMessage): string {
		return instantDay(m.at);
	}
</script>

<!-- A picture that loads late makes the thread taller: stay at its end. -->
<!-- Its own scroll, so reachable by keyboard. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
	class="thread"
	tabindex="0"
	role="log"
	aria-label="WhatsApp messages"
	aria-live="polite"
	data-testid="wa-thread"
	bind:this={box}
	{onscroll}
	onloadcapture={() => {
		if (pinned) toEnd();
	}}
>
	{#if hasMore}
		<button type="button" class="btn quiet small older" onclick={() => onolder?.()} aria-disabled={loadingMore ? 'true' : undefined}>
			{loadingMore ? 'Loading…' : 'Show older messages'}
		</button>
	{/if}
	{#if rows.length === 0}
		<p class="muted none">No messages yet.</p>
	{/if}
	{#each rows as m, i (m.id)}
		{#if i === 0 || dayOf(rows[i - 1]) !== dayOf(m)}
			<p class="day">{rowDay(dayOf(m))}</p>
		{/if}
		{@const t = ticks(m)}
		<div class="msg" class:out={m.direction === 'out'} class:failed={m.status === 'failed'} data-testid="wa-message">
			<div class="bubble">
				{#if m.media}
					{#if m.media.content_type.startsWith('image/')}
						<a href={`/api/sales/whatsapp/media/${m.media.id}`} target="_blank" rel="noopener">
							<img class="pic" src={`/api/sales/whatsapp/media/${m.media.id}`} alt={m.body && m.body !== '(picture)' ? m.body : 'Picture sent on WhatsApp'} loading="lazy" />
						</a>
					{:else}
						<a class="file" href={`/api/sales/whatsapp/media/${m.media.id}`} target="_blank" rel="noopener">{m.media.file_name}</a>
					{/if}
				{/if}
				{#if m.template}<p class="tpl">Template · {m.template}</p>{/if}
				{#if !m.media || (m.body && !['(picture)', '(document)'].includes(m.body))}
					<p class="body">{m.body}</p>
				{/if}
				<p class="meta">
					<span>{istTime(m.at)}</span>
					{#if t}<span class="tick" class:read={t.read} title={t.label}><span aria-hidden="true">{t.glyph}</span><span class="sr">{t.label}</span></span>{/if}
				</p>
			</div>
			{#if m.status === 'failed'}
				<div class="problem">
					<FailedMessage message={m} busy={sending} {onretry} messageBox={() => document.getElementById('wa-text')} />
				</div>
			{/if}
		</div>
	{/each}
</div>

<style>
	.thread {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3);
		overflow-y: auto;
		min-height: 12rem;
		max-height: 32rem;
	}
	.older {
		align-self: center;
	}
	.none {
		margin: auto;
	}
	.day {
		align-self: center;
		margin: var(--space-2) 0 0;
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.msg {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
	}
	.msg.out {
		align-items: flex-end;
	}
	.bubble {
		max-width: min(32rem, 85%);
		padding: var(--space-2) var(--space-3);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.out .bubble {
		background: var(--surface-3);
	}
	.failed .bubble {
		border-color: var(--danger);
	}
	.body {
		margin: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		color: var(--text-strong);
	}
	.tpl {
		margin: 0 0 var(--space-1);
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.meta {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
		margin: var(--space-1) 0 0;
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.tick.read {
		color: var(--text-strong);
	}
	.pic {
		display: block;
		max-width: 100%;
		max-height: 16rem;
		border-radius: var(--radius-s);
		margin-bottom: var(--space-1);
	}
	.problem {
		margin: var(--space-1) 0 0;
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
</style>
