<script lang="ts">
	/**
	 * The phone's state in the top bar, beside the bell: Ready, On call, Offline. It is never drawn
	 * over the page. `PhoneDock` (mounted in the app layout) owns the phone and sets the state this
	 * reads.
	 */
	import { phone } from './phone.svelte';
	import { pillLabel } from './pill';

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
</script>

{#if phone.state.calling && label}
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
