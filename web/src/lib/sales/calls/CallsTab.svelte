<script lang="ts">
	/**
	 * The person's Calls tab (design §8.1): time, rep, direction, result, length and the
	 * recording, played from our own storage. Loads when the tab opens; a live hint on
	 * `sales_calls` reloads it.
	 */
	import { onMount } from 'svelte';
	import { onLive } from '$lib/live/connection.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { RESULT_LABEL, formatDuration, personCalls, recordingUrl, type PersonCall } from './api';

	let { personId }: { personId: string } = $props();

	let rows = $state<PersonCall[]>([]);
	let next = $state<string | null>(null);
	let loaded = $state(false);
	let failed = $state(false);
	let playing = $state<{ id: string; url: string } | null>(null);

	async function load() {
		const page = await personCalls(personId);
		loaded = true;
		if (!page) {
			failed = true;
			return;
		}
		failed = false;
		rows = page.calls;
		next = page.next_cursor;
	}

	async function more() {
		if (!next) return;
		const page = await personCalls(personId, next);
		if (!page) return;
		rows = [...rows, ...page.calls];
		next = page.next_cursor;
	}

	async function play(id: string) {
		const url = await recordingUrl(id);
		if (!url) {
			toast('The recording could not be opened.', 'error');
			return;
		}
		playing = { id, url };
	}

	onMount(() => {
		void load();
		return onLive(['sales_calls'], () => void load());
	});

	const when = (iso: string) =>
		new Date(iso).toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
</script>

{#if loaded && failed}
	<p class="note">The calls could not be loaded.</p>
{:else if loaded && rows.length === 0}
	<EmptyState line="No calls yet." testid="calls-empty" />
{:else}
	<ul class="calls" data-testid="calls-tab">
		{#each rows as c (c.id)}
			<li class="row">
				<span class="time">{when(c.started_at)}</span>
				<span>{c.direction === 'in' ? 'In' : 'Out'}{c.source === 'phone' ? ' · own phone' : ''}</span>
				<span>{c.rep_name ?? 'Nobody'}</span>
				<span>{c.result ? RESULT_LABEL[c.result] : 'On the line'}</span>
				<span>{formatDuration(c.talk_s ?? c.duration_s)}</span>
				<span class="rec">
					{#if c.recording === 'ready'}
						{#if playing?.id === c.id}
							<!-- svelte-ignore a11y_media_has_caption -->
							<audio controls autoplay src={playing.url} data-testid="call-recording"></audio>
						{:else}
							<button type="button" class="btn quiet small" onclick={() => play(c.id)}>Play</button>
						{/if}
					{:else if c.recording === 'waiting'}
						Recording on its way
					{:else if c.result === 'answered' && c.source === 'browser'}
						No recording
					{/if}
				</span>
			</li>
		{/each}
	</ul>
	{#if next}
		<button type="button" class="btn quiet" onclick={more}>Show older calls</button>
	{/if}
{/if}

<style>
	.calls {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.row {
		display: grid;
		grid-template-columns: 9rem 6rem 1fr 7rem 6rem minmax(8rem, 1.5fr);
		gap: var(--space-3);
		align-items: center;
		min-height: var(--row);
		border-bottom: 1px solid var(--border);
		font: var(--t-body);
	}
	.time,
	.rec {
		color: var(--text-2);
		font: var(--t-label);
	}
	.note {
		color: var(--text-2);
	}
	@media (max-width: 640px) {
		.row {
			grid-template-columns: 1fr 1fr;
			padding: var(--space-2) 0;
		}
	}
</style>
