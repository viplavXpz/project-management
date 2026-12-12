<script lang="ts">
	/**
	 * The call card (design §8.1), at the bottom right of the page area (on a phone a strip right on
	 * the bottom bar), kept while moving between pages, with its room kept at the page's foot
	 * (`callSpace`) so it is never over a row's button: Connecting →
	 * Calling → On call with a timer (outside the live region: only the state is announced,
	 * A11Y-4); Mute, Keypad, Hang up. After the hang-up it says "Checking result…" until the
	 * provider's record is in (up to 10 s), then the wrap-up card takes over.
	 */
	import { onDestroy } from 'svelte';
	import { formatTimer, type Phase } from './phone.svelte';
	import { callSpace } from './space';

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

	// The state, announced when it changes; the ticking time stands beside it, outside the live
	// region, so a screen reader is not told every second (A11Y-4).
	const line = $derived(
		phase === 'starting'
			? 'Connecting…'
			: phase === 'ringing'
				? `Calling ${name}…`
				: phase === 'on_call'
					? 'On call'
					: checking
						? 'Checking result…'
						: 'Call ended'
	);
	const timer = $derived(phase === 'on_call' ? formatTimer(connectedAt ? (now - connectedAt) / 1000 : 0) : '');
	const DIGITS = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];
</script>

<section class="card" aria-label="Call" data-testid="call-card" data-phase={phase} data-bottom-bar use:callSpace>
	<p class="who">{name}</p>
	<!-- Ringing, the phone's strip says "Calling…": the name stands right beside it. -->
	<p class="line">
		<span role="status" aria-live="polite" data-testid="call-state"
			>{#if phase === 'ringing'}<span class="long">{line}</span><span class="short" aria-hidden="true">Calling…</span>{:else}{line}{/if}</span
		>{#if timer}<span data-testid="call-timer">{` · ${timer}`}</span>{/if}
	</p>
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
	/* The bottom right of the page area: left of an open side panel or Ask panel, over the
	   phone's bottom bar (`--bottom-bar-space`). */
	.card {
		position: fixed;
		right: var(--call-right, var(--space-4));
		bottom: calc(var(--bottom-bar-space) + var(--space-4));
		width: 300px;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		box-shadow: var(--shadow-float);
		z-index: var(--z-popover);
		/* A modal dialog turns the pointer off for the rest of the page (Bits): the call keeps it. */
		pointer-events: auto;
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
	.short {
		display: none;
	}
	.keypad {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: var(--space-1);
		margin-top: var(--space-3);
	}
	@media (min-width: 1024px) {
		:global(html[data-panel]) .card {
			right: calc(var(--panel) + var(--space-4));
		}
	}
	/* The calling layout's queue column is open: the card stands at its foot, its width (R44;
	   space.ts callDock). */
	@media (min-width: 768px) {
		:global(html[data-call-dock]) .card {
			left: var(--call-dock-left);
			right: auto;
			width: var(--call-dock-width);
			bottom: var(--call-dock-bottom);
			box-shadow: none;
		}
		/* Docked: Mute and Keypad share the first row in halves, Hang up takes the second. */
		:global(html[data-call-dock]) .actions {
			display: grid;
			grid-template-columns: 1fr 1fr;
		}
		:global(html[data-call-dock]) .actions > .danger {
			grid-column: 1 / -1;
		}
	}
	/* A phone: a strip right on the bottom bar, the full width, in two rows: who and the state on a
	   line of their own (read in full for a usual name), then the buttons sharing the width. */
	@media (max-width: 767px) {
		.card {
			left: 0;
			right: 0;
			bottom: var(--bottom-bar-space);
			width: auto;
			display: grid;
			grid-template-columns: minmax(0, auto) minmax(0, 1fr);
			align-items: baseline;
			column-gap: var(--space-2);
			row-gap: var(--space-2);
			padding: var(--space-2) var(--space-4);
			border-width: 1px 0 0;
			border-radius: 0;
			box-shadow: none;
		}
		.who,
		.line {
			grid-row: 1;
			margin: 0;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}
		.who {
			grid-column: 1;
		}
		.line {
			grid-column: 2;
		}
		/* Not display: none: the long text stays in the live region for screen readers. */
		.long {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip: rect(0 0 0 0);
			white-space: nowrap;
		}
		.short {
			display: inline;
		}
		.actions {
			grid-column: 1 / -1;
			grid-row: 2;
			flex-wrap: nowrap;
		}
		.actions > .btn {
			flex: 1 1 0;
		}
		.keypad {
			grid-column: 1 / -1;
			margin-top: 0;
		}
	}
</style>
