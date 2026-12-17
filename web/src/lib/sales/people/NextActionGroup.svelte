<script lang="ts">
	/**
	 * The next action's fields, one design wherever it is set (17 Dec): On (a day and a time),
	 * Do (Call, Email, WhatsApp, the checked chips) and Waiting for, each label on top of its
	 * control like every `Field`. Used by Set next action (the lead page, the Leads table's Next
	 * action cell) and Add lead.
	 */
	import { timeOptions } from '$lib/admin/hours';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Select from '$lib/ui/Select.svelte';
	import NextActionFields from './NextActionFields.svelte';
	import type { NextAction } from './next-action';

	let {
		day = $bindable(''),
		time = $bindable(''),
		action = $bindable<NextAction>('call'),
		waitingFor = $bindable(''),
		options = [],
		today,
		legend,
		optional = false,
		always = true,
		hint,
		error,
		chips = []
	}: {
		/** `YYYY-MM-DD`, or empty. */
		day?: string;
		/** `HH:MM`, or empty (any time). */
		time?: string;
		action?: NextAction;
		waitingFor?: string;
		/** The studio's "Waiting for" list. */
		options?: string[];
		today: string;
		/** A legend over the group ("Next action"); none in a dialog whose title says it. */
		legend?: string;
		optional?: boolean;
		/** Do and Waiting for show before a day is picked too (false: once there is a day). */
		always?: boolean;
		/** One line under the group while no day is picked. */
		hint?: string;
		/** What is wrong (the day is missing): under the day, in the error colour. */
		error?: string;
		/** Quick days beside the date ("Tomorrow", "3 days", "Next week"). */
		chips?: { label: string; date: string }[];
	} = $props();

	const uid = $props.id();
	const times = $derived(timeOptions([time].filter(Boolean)));
</script>

<fieldset class="group" class:nested={!!legend} data-testid="next-action-group">
	{#if legend}<legend>{legend}{#if optional}{' '}<span class="opt">(optional)</span>{/if}</legend>{/if}
	<div class="sub" role="group" aria-labelledby="{uid}-on">
		<span class="label" id="{uid}-on">On</span>
		{#if chips.length}
			<div class="line">
				{#each chips as c (c.label)}
					<button type="button" class="btn quiet choice" aria-pressed={day === c.date} onclick={() => (day = c.date)}>{c.label}</button>
				{/each}
			</div>
		{/if}
		<div class="line">
			<DatePicker bind:value={day} label="Next action day" min={today} {today} placeholder="Pick a date" />
			<div class="time"><Select bind:value={time} label="Next action time" placeholder="Any time" options={times} testid="next-time" /></div>
		</div>
		{#if error}<p class="err" role="alert">{error}</p>{/if}
	</div>
	{#if always || day}
		<NextActionFields bind:action bind:waitingFor {options} stack />
	{:else if hint}
		<p class="hint">{hint}</p>
	{/if}
</fieldset>

<style>
	.group {
		display: grid;
		gap: var(--space-3);
		border: 0;
		padding: 0;
		margin: 0;
		min-width: 0;
	}
	/* As a field's label (review 4.6): no legend inset, "(optional)" in the same light weight. */
	legend {
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	.opt {
		font-weight: 400;
	}
	.sub {
		display: grid;
		gap: var(--space-1);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	/* Under a legend the parts' labels are lighter than the legend itself. */
	.nested .label,
	.nested :global(.row.stack .label) {
		font-weight: 400;
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.line > :global(*) {
		flex: 1 1 9rem;
	}
	.line > :global(.btn) {
		flex: none;
	}
	.time {
		min-width: 0;
	}
	.hint,
	.err {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.err {
		color: var(--danger);
	}
</style>
