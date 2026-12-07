<!--
	Client delays: what is on record, and writing one down by hand (late feedback is recorded by
	itself). Studio only. Nothing moves by itself: a new date is asked for separately.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import type { DelayFlag, StudioMilestone } from '$lib/project/types';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';

	let { projectId, flags, milestones, canAdd, formId, dirty = $bindable(false) }: {
		projectId: string;
		flags: DelayFlag[];
		milestones: StudioMilestone[];
		canAdd: boolean;
		formId: string;
		dirty?: boolean;
	} = $props();

	const milestoneOptions = $derived([{ value: '', label: 'None' }, ...milestones.map((m) => ({ value: m.id, label: m.name }))]);
	const mutator = useMutator();
	let milestone = $state('');
	let expected = $state('');
	let arrived = $state('');
	let note = $state('');
	let message = $state('');
	let tried = $state(false);
	$effect(() => {
		dirty = note.trim() !== '' || expected !== '' || arrived !== '';
	});

	function choose(id: string) {
		milestone = id;
		const m = milestones.find((x) => x.id === id);
		// The day it was due is known: the agreed one, else the planned end.
		if (m && !expected) expected = m.agreed_date ?? m.planned_end;
	}

	async function add(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		tried = true;
		if (!expected || !arrived) return;
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `/api/projects/${projectId}/delay-flags`, {
					milestone_id: milestone || undefined,
					expected_on: expected,
					arrived_on: arrived,
					note: note.trim()
				}),
			{
				done: 'Delay recorded.',
				onOk: () => {
					note = expected = arrived = milestone = '';
					tried = false;
				}
			}
		);
		message = messageOf(result);
	}
</script>

<p class="small">Only the studio sees this. Nothing moves by itself.</p>
{#if flags.length === 0}
	<p>No delays recorded.</p>
{:else}
	<ul>
		{#each flags as f (f.id)}
			<li data-testid="delay-flag">
				<strong>{f.milestone_name ?? 'General'}</strong>
				<span>{f.days_late} {f.days_late === 1 ? 'day' : 'days'} late: due {rowDay(f.expected_on)}, came {rowDay(f.arrived_on)}</span>
				{#if f.note}<span class="small">{f.note}</span>{/if}
				{#if f.settled_at}<span class="small">The dates stayed as they were</span>{/if}
			</li>
		{/each}
	</ul>
{/if}
{#if canAdd}
	<form id={formId} class="ui-form" onsubmit={add} oninput={() => (message = '')} onchange={() => (message = '')} novalidate>
		<h3>Record a delay</h3>
		<Field label="Milestone" optional width="full">
			{#snippet children(a)}
				<Select value={milestone} options={milestoneOptions} onValueChange={(v) => ((message = ''), choose(v))} {...a.kit} />
			{/snippet}
		</Field>
		<div class="two">
			<Field label="Expected on" width="full" error={tried && !expected ? 'When was it due?' : ''}>
				{#snippet children(a)}<DatePicker bind:value={expected} label="Expected on" onValueChange={() => (message = '')} {...a.kit} />{/snippet}
			</Field>
			<Field label="Arrived on" width="full" error={tried && !arrived ? 'When did it come?' : ''}>
				{#snippet children(a)}<DatePicker bind:value={arrived} label="Arrived on" onValueChange={() => (message = '')} {...a.kit} />{/snippet}
			</Field>
		</div>
		<Field label="Note" optional width="full">
			{#snippet children(a)}<input class="input" type="text" maxlength="500" bind:value={note} {...a.input} />{/snippet}
		</Field>
		<FormMessage {message} />
	</form>
{/if}

<style>
	p {
		margin: 0 0 var(--space-3);
	}
	ul {
		list-style: none;
		margin: 0 0 var(--space-5);
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: grid;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	h3 {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	form {
		display: grid;
		gap: var(--space-3);
	}
	/* The container owns the gap. */
	form :global(.fld + .fld) {
		margin: 0;
	}
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-3);
	}
</style>
