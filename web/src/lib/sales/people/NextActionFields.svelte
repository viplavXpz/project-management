<script lang="ts">
	/**
	 * Do (Call, Email, WhatsApp) and Waiting for (the studio's list, or "Other…" and the rep's
	 * own words), beside a next action day (CRM feedback, 14 Dec). `stack` puts each label on top
	 * of its control, as every `Field` (Set next action, Add lead); without it the labels stand on
	 * the left, as the outcome form's rows.
	 */
	import { untrack } from 'svelte';
	import Select from '$lib/ui/Select.svelte';
	import { ACTION_LABEL, WAITING_MAX, WAITING_OTHER, type NextAction } from './next-action';

	let {
		action = $bindable<NextAction>('call'),
		waitingFor = $bindable(''),
		options = [],
		stack = false
	}: {
		action?: NextAction;
		waitingFor?: string;
		/** The studio's "Waiting for" list. */
		options?: string[];
		/** Labels on top of their controls. */
		stack?: boolean;
	} = $props();

	const uid = $props.id();
	const ACTIONS: NextAction[] = ['call', 'email', 'whatsapp'];
	// A value not in the list is the rep's own words: "Other…" with the text shown.
	// Read once, when the fields open: later list changes do not flip a choice already shown.
	let other = $state(untrack(() => waitingFor !== '' && !options.includes(waitingFor)));
	const choice = $derived(other ? WAITING_OTHER : waitingFor);
	const choices = $derived([
		{ value: '', label: 'Nothing' },
		...options.map((o) => ({ value: o, label: o })),
		{ value: WAITING_OTHER, label: 'Other…' }
	]);
	function choose(v: string) {
		if (v === WAITING_OTHER) {
			other = true;
			if (options.includes(waitingFor)) waitingFor = '';
		} else {
			other = false;
			waitingFor = v;
		}
	}
</script>

<div class="row" class:stack role="group" aria-labelledby="{uid}-do" data-testid="next-action-fields">
	<span class="label" id="{uid}-do">Do</span>
	<div class="chips">
		{#each ACTIONS as a (a)}
			<button type="button" class="btn quiet choice" aria-pressed={action === a} onclick={() => (action = a)} data-testid="next-do-{a}">{ACTION_LABEL[a]}</button>
		{/each}
	</div>
</div>
<div class="row" class:stack>
	<span class="label" id="{uid}-wait">Waiting for</span>
	<div class="wait">
		<Select value={choice} label="Waiting for" placeholder="Nothing" options={choices} onValueChange={choose} testid="waiting-for" />
		{#if other}
			<input
				class="input"
				aria-label="Waiting for, in your words"
				maxlength={WAITING_MAX}
				bind:value={waitingFor}
				data-testid="waiting-for-other"
			/>
		{/if}
	</div>
</div>

<style>
	.row {
		display: grid;
		grid-template-columns: 6.5rem minmax(0, 1fr);
		align-items: center;
		gap: var(--space-2);
	}
	/* Labels on top: the Field's look (label, then the control, 4 px apart). */
	.row.stack {
		grid-template-columns: minmax(0, 1fr);
		align-items: start;
		gap: var(--space-1);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.chips,
	.wait {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.wait .input {
		flex: 1 1 12rem;
		min-width: 0;
	}
</style>
