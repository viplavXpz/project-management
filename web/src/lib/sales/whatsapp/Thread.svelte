<script lang="ts" module>
	/**
	 * A message Meta didn't answer for (a timeout): it may have gone already, so Retry asks before
	 * sending a second copy (round 5, 4.3). The rep's own words, and the reminder job's.
	 */
	export function mayHaveGone(error: string | null | undefined): boolean {
		return /may (or may not )?have gone/i.test(error ?? '');
	}
</script>

<script lang="ts">
	/**
	 * The messages of one person, newest at the bottom (design §8.4): what they wrote on the left,
	 * what we sent on the right with its ticks (sent, delivered, read). A message that did not go
	 * says why and offers Retry. The list is a log, so a new message is read out.
	 */
	import { instantDay, istTime, rowDay } from '$lib/format';
	import { oldestFirst, ticks } from './window';
	import type { WaMessage } from './types';

	let {
		messages,
		hasMore = false,
		loadingMore = false,
		onolder,
		onretry
	}: {
		/** Newest first, as the API gives them. */
		messages: WaMessage[];
		hasMore?: boolean;
		loadingMore?: boolean;
		onolder?: () => void;
		onretry?: (m: WaMessage) => void;
	} = $props();

	const rows = $derived(oldestFirst(messages));
	/** The message whose Retry is asking "Send again?". */
	let asking = $state<string | null>(null);

	function retry(m: WaMessage) {
		if (mayHaveGone(m.error) && asking !== m.id) {
			asking = m.id;
			return;
		}
		asking = null;
		onretry?.(m);
	}

	function dayOf(m: WaMessage): string {
		return instantDay(m.at);
	}
</script>

<div class="thread" role="log" aria-label="WhatsApp messages" aria-live="polite" data-testid="wa-thread">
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
				<p class="problem" role="alert">
					{m.error ?? 'WhatsApp did not accept the message.'}
					{#if onretry}
						{#if asking === m.id}
							<span class="ask" data-testid="wa-retry-ask">
								It may have gone already. Send again?
								<button type="button" class="btn text small" onclick={() => retry(m)}>Send again</button>
								<button type="button" class="btn text small" onclick={() => (asking = null)}>Cancel</button>
							</span>
						{:else}
							<button type="button" class="btn text small" onclick={() => retry(m)}>Retry</button>
						{/if}
					{/if}
				</p>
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
		font: var(--t-tiny);
		color: var(--danger);
	}
	.ask {
		display: block;
		color: var(--text-strong);
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
</style>
