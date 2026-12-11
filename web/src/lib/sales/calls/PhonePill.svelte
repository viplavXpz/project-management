<script lang="ts">
	/**
	 * The phone's state: Ready, On call, Offline. It is never drawn over the page. `PhoneDock`
	 * (mounted in the app layout) owns the phone and sets the state this reads.
	 *
	 * Two forms. The pill (the top bar, beside the bell). The row (`row`: the sidebar's foot):
	 * "Phone ready", "On a call 02:14", "Phone offline"; pressing it says more (the problem, when
	 * there is one). The row's ticking time is outside any live region; a separate polite region
	 * announces only the changes of state ("On a call", "Phone offline": A11Y-4). Folded, the row
	 * is its dot, with its words as the name and the tooltip.
	 */
	import Popover from '$lib/ui/Popover.svelte';
	import { BESIDE_SIDEBAR } from '$lib/shell/beside';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { formatTimer, phone } from './phone.svelte';
	import { pillLabel, rowLabel } from './pill';

	let {
		row = false,
		folded = false,
		side = 'right'
	}: {
		row?: boolean;
		folded?: boolean;
		/** Where the row's detail opens: right of the sidebar, below the row in the More sheet. */
		side?: 'right' | 'bottom';
	} = $props();

	const label = $derived(pillLabel(phone.state.dock, phone.state.onCall));
	let showProblem = $state(false);
	let detailTop = $state(0);
	// A problem that clears closes the detail, so it cannot reopen by itself with the next one.
	$effect(() => {
		if (!phone.state.problem) showProblem = false;
	});
	function toggle() {
		showProblem = !showProblem;
		// Under the top bar wherever it is (it is static while previewing as someone).
		detailTop = document.querySelector('[data-testid="top-bar"]')?.getBoundingClientRect().bottom ?? 0;
	}
	const lit = $derived(phone.state.onCall || phone.state.dock === 'ready');

	// ---- The row ----
	const words = $derived(rowLabel(phone.state.dock, phone.state.onCall));
	let now = $state(Date.now());
	$effect(() => {
		if (!row || !phone.state.onCall) return;
		now = Date.now();
		const tick = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(tick);
	});
	const since = $derived(phone.state.onCallSince);
	const time = $derived(phone.state.onCall && since ? formatTimer((now - since) / 1000) : '');
	let detailOpen = $state(false);
	/** What pressing the row says. */
	const detail = $derived(
		phone.state.problem ??
			(phone.state.onCall
				? 'The call is in the call card at the bottom of the page.'
				: phone.state.dock === 'ready'
					? 'Calls you start ring in this browser.'
					: phone.state.dock === 'other_tab'
						? 'Another tab of the portal is the phone. Calls ring there.'
						: 'The phone is not connected. Reload the page to try again.')
	);
</script>

{#if row}
	{#if phone.state.calling && words}
		<Popover bind:open={detailOpen} label={words} {side} sideOffset={side === 'right' ? BESIDE_SIDEBAR : undefined} align={side === 'right' ? 'end' : 'start'}>
			{#snippet trigger({ props })}
				<Tooltip text={words} side="right" delay={200} disabled={!folded} triggerProps={props}>
					{#snippet children({ props: merged })}
						<button
							type="button"
							{...merged}
							class="ui-navrow phone-row"
							class:folded
							aria-label={phone.state.problem ? `${words}, there is a problem` : words}
							data-testid="phone-dock"
							data-state={phone.state.dock}
						>
							<span class="ui-navrow__icon state"><span class="dot" data-on={lit} data-problem={!!phone.state.problem}></span></span>
							<span class="ui-navrow__label">{words}{#if time}{' '}<span class="num">{time}</span>{/if}</span>
						</button>
					{/snippet}
				</Tooltip>
			{/snippet}
			<p class="detail-text" class:is-problem={!!phone.state.problem} data-testid="phone-problem-text">{detail}</p>
		</Popover>
		<!-- Changes of state only: never the time. -->
		<span class="sr-only" aria-live="polite" data-testid="phone-announce">{words}</span>
	{/if}
{:else if phone.state.calling && label}
	<div class="pill" data-testid="phone-dock" data-state={phone.state.dock} role="status" aria-live="polite">
		<span class="dot" data-on={lit}></span>
		<span class="text">{label}</span>
		{#if phone.state.problem}
			<!-- The detail is real text, reachable by touch and keyboard: a button opens it. -->
			<button type="button" class="problem" aria-expanded={showProblem} onclick={toggle} data-testid="phone-problem">Problem</button>
		{/if}
	</div>
	{#if phone.state.problem && showProblem}
		<p class="detail" role="alert" style:top="{detailTop}px" data-testid="phone-problem-text">{phone.state.problem}</p>
	{/if}
{/if}

<style>
	.pill {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 32px;
		margin-right: var(--space-2);
		padding: 0 var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		font: var(--t-label);
		color: var(--text-strong);
		white-space: nowrap;
	}
	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-2);
	}
	.dot[data-on='true'] {
		background: var(--success);
	}
	/* The row's icon place: a dot the size of an icon's middle, so the words line up. */
	.state {
		width: 19px;
		justify-content: center;
	}
	.folded .state {
		width: 20px;
	}
	/* A problem: the dot is hollow and red, never colour alone (the name says it too). */
	.dot[data-problem='true'] {
		background: transparent;
		border: 2px solid var(--danger);
	}
	.detail-text {
		margin: 0;
		max-width: 18rem;
	}
	.detail-text.is-problem {
		color: var(--danger);
	}
	.problem {
		padding: 0;
		border: 0;
		background: none;
		color: var(--danger);
		font: inherit;
		text-decoration: underline;
		cursor: pointer;
	}
	.detail {
		position: fixed;
		right: var(--space-2);
		z-index: var(--z-toast, 50);
		max-width: min(24rem, calc(100vw - 2 * var(--space-2)));
		margin: 0;
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
		color: var(--text-strong);
	}
	/* A phone's top bar has no room for words: the dot and the state only. */
	@media (max-width: 480px) {
		.pill {
			padding: 0 var(--space-2);
		}
	}
</style>
