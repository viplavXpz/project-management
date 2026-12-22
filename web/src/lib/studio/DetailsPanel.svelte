<!--
	The project's rare settings in the side panel: name, kind of job, rounds, who sends feedback, and
	the client company while nothing has reached a client (the server decides: `company_fixed`).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { listCompanies, type CompanyItem } from '$lib/companies/list';
	import type { StudioProject } from '$lib/project/types';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { fieldCopy, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';

	let { project, formId, offerCompany, dirty = $bindable(false), onsaved }: {
		project: StudioProject;
		formId: string;
		/** The plan was never sent: the company may still be wrong and changed. */
		offerCompany: boolean;
		dirty?: boolean;
		onsaved: () => void;
	} = $props();

	const ROUND_MODES = [
		{ value: 'project', label: 'Shared across the project', hint: 'One count for the whole project' },
		{ value: 'milestone', label: 'On each review milestone', hint: 'Every review milestone gets the same number' }
	];
	/** 0125: the way rounds are counted is fixed once the client has sent one. */
	const modeFixed = $derived(!!project.round_mode_fixed);

	const SEND_MODES = [
		{ value: 'any_member', label: 'Anyone at the client (default)' },
		{ value: 'client_lead_only', label: 'Only client leads' }
	];

	const mutator = useMutator();
	let companies = $state<CompanyItem[]>([]);
	onMount(async () => {
		if (!offerCompany) return;
		try {
			// A project's client is a client: prospects are not offered here.
			companies = (await listCompanies(fetch, { stage: 'client' })) ?? [];
		} catch {
			// The field stays away: everything else works.
		}
	});

	const fields = fieldCopy(() => ({
		name: project.name,
		company: project.client_company_id,
		jobType: project.job_type ?? '',
		rounds: project.round_limit as number | null,
		roundMode: project.round_mode as string,
		mode: project.feedback_send_mode
	}));
	const f = fields.draft;
	let message = $state('');
	let tried = $state(false);
	/** What was saved last: the page's new data may arrive a moment later, and nothing is lost by
	 *  closing. Anything typed after it counts as unsaved again. */
	let savedAs = $state<string | null>(null);
	const typed = $derived(JSON.stringify(f));
	$effect(() => {
		dirty = fields.dirty && typed !== savedAs;
	});
	const roundsOk = $derived(f.rounds !== null && Number.isInteger(f.rounds) && f.rounds >= 0 && f.rounds <= 20);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		message = '';
		tried = true;
		if (!f.name.trim() || !roundsOk) return;
		const changed = fields.changed();
		const body: Record<string, unknown> = {};
		if ('name' in changed) body.name = f.name.trim();
		if ('company' in changed) body.company_id = f.company;
		if ('jobType' in changed) body.job_type = f.jobType.trim();
		if ('rounds' in changed) body.round_limit = f.rounds;
		if ('roundMode' in changed) body.round_mode = f.roundMode;
		if ('mode' in changed) body.feedback_send_mode = f.mode;
		if (Object.keys(body).length === 0) return onsaved();
		const sent = typed;
		const result = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/projects/${project.id}`, body), {
			done: 'Project details saved.',
			messages: {
				company_fixed: 'Something already reached this client, so the project stays with them.',
				round_mode_locked: 'The client has sent a round already, so how rounds are counted stays as it is. You can still change the number.'
			},
			onOk: () => fields.saved(changed)
		});
		message = messageOf(result);
		if (result.status === 'ok') {
			savedAs = sent;
			dirty = typed !== sent;
			onsaved();
		}
	}
</script>

<form id={formId} class="ui-form" onsubmit={save} oninput={() => (message = '')} novalidate>
	<Field label="Project name" width="full" error={tried && !f.name.trim() ? 'Enter a project name.' : ''}>
		{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={f.name} {...a.input} />{/snippet}
	</Field>
	{#if companies.length > 1}
		<Field label="Client" width="full" hint="Can change until something is sent or shared">
			{#snippet children(a)}
				<Select bind:value={f.company} options={companies.map((c) => ({ value: c.id, label: c.name }))} onValueChange={() => (message = '')} {...a.kit} />
			{/snippet}
		</Field>
	{/if}
	<Field label="Kind of project" optional width="full">
		{#snippet children(a)}<input class="input" type="text" maxlength="60" bind:value={f.jobType} {...a.input} />{/snippet}
	</Field>
	{#if modeFixed}
		<p class="fixed" data-testid="round-mode-fixed">
			Review rounds: {project.round_mode === 'milestone' ? 'on each review milestone' : 'shared across the project'}. Set when the first round was sent.
		</p>
	{:else}
		<Field label="How review rounds are counted" width="full">
			{#snippet children(a)}
				<Select bind:value={f.roundMode} options={ROUND_MODES} onValueChange={() => (message = '')} {...a.kit} />
			{/snippet}
		</Field>
	{/if}
	<Field
		label={f.roundMode === 'milestone' ? 'Review rounds on each milestone' : 'Review rounds included'}
		width="date"
		error={tried && !roundsOk ? 'Review rounds must be a whole number from 0 to 20.' : ''}
		hint={f.rounds === 0
			? 'Every review round needs your OK: each send arrives as an extra round for a Lead Artist to accept.'
			: 'Past this, a send arrives as an extra round for a Lead Artist to accept or decline.'}
	>
		{#snippet children(a)}<input class="input" type="number" min="0" max="20" step="1" inputmode="numeric" bind:value={f.rounds} {...a.input} />{/snippet}
	</Field>
	<Field label="Who can send feedback" width="full">
		{#snippet children(a)}
			<Select bind:value={f.mode} options={SEND_MODES} onValueChange={() => (message = '')} {...a.kit} />
		{/snippet}
	</Field>
	<FormMessage {message} />
</form>

<style>
	form {
		display: grid;
		gap: var(--space-4);
	}
	.fixed {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	/* The container owns the gap. */
	form :global(.fld + .fld) {
		margin: 0;
	}
</style>
