<script lang="ts">
	/**
	 * The call card (design §8.1), bottom right, kept while moving between pages: Connecting →
	 * Calling → On call with a timer; Mute, Keypad, Hang up. After the hang-up it says "Checking
	 * result…" until the provider's record is in (up to 10 s), then the wrap-up card takes over.
	 */
	import { onDestroy } from 'svelte';
	import { formatTimer, type Phase } from './phone.svelte';

	let {
		phase,
		name,
		connectedAt,
		checking,
		muted,
		onmute,
		ondigit,
		onhangup
	}: {
		phase: Phase;
		name: string;
		connectedAt: number | null;
		checking: boolean;
		muted: boolean;
		onmute: () => void;
		ondigit: (d: string) => void;
		onhangup: () => void;
	} = $props();

	let now = $state(Date.now());
	let keypad = $state(false);
	// The timer only ticks on a call (a clock on screen, not a request).
	let tick: ReturnType<typeof setInterval> | null = null;
	$effect(() => {
		if (phase === 'on_call' && !tick) tick = setInterval(() => (now = Date.now()), 1000);
		if (phase !== 'on_call' && tick) {
			clearInterval(tick);
			tick = null;
		}
	});
	onDestroy(() => {
		if (tick) clearInterval(tick);
	});

	const line = $derived(
		phase === 'starting'
			? 'Connecting…'
			: phase === 'ringing'
				? `Calling ${name}…`
				: phase === 'on_call'
					? `On call · ${formatTimer(connectedAt ? (now - connectedAt) / 1000 : 0)}`
					: checking
						? 'Checking result…'
						: 'Call ended'
	);
	const DIGITS = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];
</script>

<section class="card" aria-label="Call" data-testid="call-card" data-phase={phase}>
	<p class="who">{name}</p>
	<p class="line" role="status" aria-live="polite">{line}</p>
	{#if phase === 'on_call'}
		<div class="actions">
			<button type="button" class="btn quiet" aria-pressed={muted} onclick={onmute}>{muted ? 'Unmute' : 'Mute'}</button>
			<button type="button" class="btn quiet" aria-expanded={keypad} onclick={() => (keypad = !keypad)}>Keypad</button>
			<button type="button" class="btn danger" onclick={onhangup} data-testid="call-hang-up">Hang up</button>
		</div>
		{#if keypad}
			<div class="keypad" role="group" aria-label="Keypad">
				{#each DIGITS as d (d)}
					<button type="button" class="btn quiet" onclick={() => ondigit(d)}>{d}</button>
				{/each}
			</div>
		{/if}
	{:else if phase === 'starting' || phase === 'ringing'}
		<div class="actions">
			<button type="button" class="btn danger" onclick={onhangup} data-testid="call-hang-up">Hang up</button>
		</div>
	{/if}
</section>

<style>
	.card {
		position: fixed;
		right: var(--space-4);
		bottom: var(--space-4);
		width: 300px;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		box-shadow: var(--shadow-float);
		z-index: var(--z-popover);
	}
	.who {
		font: var(--t-strong);
		margin: 0;
	}
	.line {
		font: var(--t-label);
		color: var(--text-2);
		margin: var(--space-1) 0 var(--space-3);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.keypad {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: var(--space-1);
		margin-top: var(--space-3);
	}
</style>
