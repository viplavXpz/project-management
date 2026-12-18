<!--
	The fields of one milestone: its name, its kind, its dates and its people. The one set that Create
	project (`project-draft/PlanRows`) and the project page (`studio/PlanRow`) both draw, so the two
	cannot drift apart. It saves nothing and keeps nothing: each change is told to the caller. It draws
	three cells (`.name`, `.dates`, `.who`) and leaves the row's grid to the caller.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Combobox from '$lib/ui/Combobox.svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import PickList from '$lib/ui/PickList.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { DayRange, Option } from '$lib/ui/types';

	let {
		label,
		name,
		nameError = '',
		nameErrorId,
		invalid = false,
		disabled = false,
		quietKind = false,
		guides = false,
		kind,
		kinds,
		kindNote,
		dates,
		datesText,
		datesNote,
		people,
		peopleText = '',
		options = [],
		pick = 'search',
		underName,
		underDates,
		underPeople,
		peopleNote,
		onname,
		onnamekey,
		onnamedone,
		onkind,
		ondates,
		onpeople
	}: {
		/** The milestone as the fields' names say it ("Modelling", "milestone 3"). */
		label: string;
		name: string;
		nameError?: string;
		nameErrorId?: string;
		invalid?: boolean;
		disabled?: boolean;
		/** The kind as small text beside what follows it, instead of a field of its own. */
		quietKind?: boolean;
		/** The walk-throughs point at these dates and people (the project page). */
		guides?: boolean;
		kind: string;
		/** The kinds to choose from; null: it cannot change, and `kindNote` says what it is. */
		kinds: Option[] | null;
		kindNote?: Snippet;
		/** null: they cannot change here, and `datesNote` says them. */
		dates: DayRange | null;
		datesText?: string;
		datesNote?: Snippet;
		/** null: they cannot change here, and `peopleNote` says them. */
		people: string[] | null;
		/** The chosen people in words (`pick="list"`). */
		peopleText?: string;
		options?: Option[];
		/** `search`: type to find, each press is told (Create). `list`: tick in a list, told once when it closes. */
		pick?: 'search' | 'list';
		underName?: Snippet;
		underDates?: Snippet;
		underPeople?: Snippet;
		peopleNote?: Snippet;
		/** Every key. */
		onname: (text: string) => void;
		/** Enter and Escape are the caller's. */
		onnamekey?: (event: KeyboardEvent) => void;
		/** The field was left. */
		onnamedone?: () => void;
		onkind: (kind: string) => void;
		ondates: (dates: DayRange) => void;
		onpeople: (ids: string[]) => void;
	} = $props();
</script>

<div class="name" role="group" aria-label={label}>
	<input
		class="input"
		type="text"
		maxlength="120"
		autocomplete="off"
		placeholder="Milestone name"
		aria-label="Name of {label}"
		aria-invalid={invalid ? 'true' : undefined}
		aria-describedby={nameError ? nameErrorId : undefined}
		{disabled}
		value={name}
		oninput={(e) => onname(e.currentTarget.value)}
		onblur={() => onnamedone?.()}
		onkeydown={onnamekey}
	/>
	{#if nameError}<p class="bad" id={nameErrorId}>{nameError}</p>{/if}
	{#if quietKind}
		<div class="line">
			{#if kinds}
				<div class="kind small"><Select label="Kind of {label}" value={kind} options={kinds} {disabled} onValueChange={onkind} /></div>
			{:else}{@render kindNote?.()}{/if}
			{@render underName?.()}
		</div>
	{:else}
		{#if kinds}
			<div class="kind"><Select label="Kind of {label}" value={kind} options={kinds} {disabled} onValueChange={onkind} /></div>
		{:else}{@render kindNote?.()}{/if}
		{@render underName?.()}
	{/if}
</div>
<div class="dates" data-guide={guides ? 'milestone-dates' : undefined}>
	{#if dates}
		<!-- What is chosen is told, not kept: a day that was refused is not there when it opens again. -->
		<DateRangePicker
			{disabled}
			label="Dates of {label}"
			bind:value={() => dates, () => {}}
			text={datesText}
			onValueChange={(v) => {
				if (v.start && v.end) ondates(v);
			}}
		/>
	{:else}{@render datesNote?.()}{/if}
	{@render underDates?.()}
</div>
<div class="who" data-guide={guides ? 'assign' : undefined}>
	{#if people}
		{#if pick === 'list'}
			<PickList multiple look="field" label="People on {label}" text={peopleText} placeholder="Choose people" values={people} {options} {disabled} onpick={onpeople} />
		{:else}
			<Combobox
				{disabled}
				multiple
				label="People on {label}"
				placeholder={people.length > 0 ? 'Add someone' : 'Choose people'}
				values={people}
				{options}
				onValueChange={(v) => onpeople(v as string[])}
			/>
		{/if}
	{:else}{@render peopleNote?.()}{/if}
	{@render underPeople?.()}
</div>

<style>
	.name {
		display: grid;
		align-content: start;
		min-width: 0;
		gap: var(--space-2);
	}
	.kind {
		max-width: 10rem;
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-2);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* The kind as small text with its arrow, in line with what follows it. */
	.kind.small :global(.ui-field) {
		width: auto;
		min-height: var(--hit-s);
		gap: 2px;
		padding: 0;
		border-color: transparent;
		background: none;
		color: var(--text);
		font: var(--t-label);
	}
	.kind.small :global(.ui-field:hover:not(:disabled)) {
		color: var(--text-strong);
	}
	.bad {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--danger);
	}
	.dates,
	.who {
		display: grid;
		align-content: start;
		justify-items: start;
		gap: var(--space-1);
		min-width: 0;
	}
	.dates :global(.ui-field),
	.who :global(:is(.ui-combo, .ui-field)) {
		width: 100%;
	}
	/* Only the cells' own plain lines: a field's arrow is a span too, but not directly in the cell. */
	.dates > :global(span),
	.who > :global(span) {
		padding-top: var(--space-1);
	}
</style>
