<!--
	"Add milestone": an empty row under the last one, with the same fields. It saves itself once it has
	a name and dates, and then stands where its dates put it. A "no" to the question about the sent
	plan, or a refusal, keeps the row and everything typed in it, with a button to try again.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import MilestoneFields from '$lib/plan/MilestoneFields.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { DayRange, Option } from '$lib/ui/types';
	import { KIND_HINT } from './milestones';
	import { askPlanChange } from './plan-change';

	let { projectId, planStatus, today, hasDelivery, first, dirty = $bindable(false), onclose }: {
		projectId: string;
		planStatus: string;
		today: string;
		hasDelivery: boolean;
		/** The plan has no milestone yet: the first one is work, not the delivery. */
		first: boolean;
		dirty?: boolean;
		/** Saved, or given up: the row goes. */
		onclose: () => void;
	} = $props();

	const mutator = useMutator();
	let root = $state<HTMLLIElement>();
	let name = $state('');
	// svelte-ignore state_referenced_locally
	let kind = $state(hasDelivery || first ? 'review' : 'delivery');
	let dates = $state<DayRange>({ start: '', end: '' });
	let left = $state(false);
	let message = $state('');
	/** Held back once: from then on the person presses. */
	let held = $state(false);

	const kinds = $derived<Option[]>([
		{ value: 'review', label: 'Review' },
		{ value: 'internal', label: 'Internal' },
		...(hasDelivery ? [] : [{ value: 'delivery', label: 'Final delivery' }])
	]);
	const ready = $derived(!!name.trim() && !!dates.start && !!dates.end);
	const datesText = $derived(!dates.start ? 'Choose dates' : dates.start === dates.end ? rowDay(dates.start, today) : `${rowDay(dates.start, today)} to ${rowDay(dates.end, today)}`);
	$effect(() => {
		dirty = !!name.trim() || !!dates.start;
	});

	onMount(() => {
		root?.scrollIntoView({ block: 'nearest' });
		root?.querySelector('input')?.focus();
	});

	async function save() {
		if (!ready || mutator.busy) return;
		message = '';
		const facing = kind !== 'internal';
		if (!(await askPlanChange(planStatus, { what: 'add', shown: facing, joins: facing }))) {
			held = true;
			return;
		}
		const result = await mutator.run(
			() => sendJson(fetch, 'POST', `/api/projects/${projectId}/milestones`, { name: name.trim(), kind, planned_start: dates.start, planned_end: dates.end }),
			{ done: 'Milestone added.' }
		);
		if (result.status === 'ok') {
			dirty = false;
			return onclose();
		}
		held = true;
		message = messageOf(result, { confirmed: true });
	}
	/** By itself the first time; after a "no" or a refusal only when it is pressed. */
	const maybe = () => {
		if (!held) void save();
	};
</script>

<li class="new" data-testid="new-milestone" bind:this={root}>
	<MilestoneFields
		label={name.trim() || 'the new milestone'}
		{name}
		nameError={left && !name.trim() && !!dates.start ? 'Give it a name.' : ''}
		nameErrorId="new-milestone-name"
		invalid={left && !name.trim() && !!dates.start}
		{kind}
		{kinds}
		quietKind
		{dates}
		{datesText}
		people={null}
		onname={(text) => {
			name = text;
			message = '';
		}}
		onnamekey={(e) => {
			if (e.isComposing) return;
			if (e.key === 'Enter') {
				e.preventDefault();
				if (ready) void save();
				else if (name.trim()) root?.querySelector<HTMLElement>('.dates button')?.focus();
			} else if (e.key === 'Escape' && !name.trim()) {
				e.stopPropagation();
				onclose();
			}
		}}
		onnamedone={() => {
			left = true;
			maybe();
		}}
		onkind={(k) => {
			kind = k;
			message = '';
		}}
		ondates={(v) => {
			dates = v;
			message = '';
			maybe();
		}}
		onpeople={() => {}}
	>
		{#snippet underName()}<span>{KIND_HINT[kind]}</span>{/snippet}
		{#snippet peopleNote()}<span class="dim">Once it is added</span>{/snippet}
		{#snippet underDates()}{#if name.trim() && !dates.start}<span class="dim">It is added when it has dates</span>{/if}{/snippet}
	</MilestoneFields>
	<div class="acts">
		{#if held}<button type="button" class="btn quiet small" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined} onclick={save}>Add it</button>{/if}
		<button type="button" class="btn quiet small" onmousedown={(e) => e.preventDefault()} onclick={onclose}>Cancel<span class="sr-only"> the new milestone</span></button>
	</div>
	{#if message}<p class="msg" role="alert">{message}</p>{/if}
</li>

<style>
	.new {
		display: grid;
		grid-template-columns: var(--plan-columns);
		gap: var(--space-1) var(--space-4);
		align-items: start;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
		scroll-margin: var(--space-8) 0;
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		grid-column: 4 / 6;
		padding-top: calc((var(--hit) - var(--hit-s)) / 2);
	}
	.dim,
	.msg {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.msg {
		grid-column: 1 / -1;
		margin: 0;
		color: var(--danger);
	}
	@container plan (max-width: 56rem) {
		.new {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		}
		.new > :global(.name),
		.acts {
			grid-column: 1 / -1;
		}
	}
	@media (max-width: 767px) {
		.new,
		.new > :global(*) {
			grid-template-columns: minmax(0, 1fr);
			grid-column: 1 / -1;
		}
	}
</style>
