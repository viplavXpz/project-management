<script lang="ts">
	/**
	 * Mark onboarded (design §11): the project name and the client contacts. Making the client and
	 * the draft project happens on the server; nobody is invited.
	 */
	import { goto } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { afterOnboard, canSave, DIFFERENT_COMPANY, existingClient, existingText, missing, ONBOARD_MESSAGES, preselected, requestBody, SAME_COMPANY, type OnboardCheck } from './onboard';

	let {
		open = $bindable(false),
		companyId,
		check,
		ondone
	}: {
		open?: boolean;
		companyId: string;
		check: OnboardCheck;
		/** The project was made; `projectId` for the "Open project" link. */
		ondone?: (projectId: string) => void;
	} = $props();

	const existing = $derived(existingClient(check));
	let projectName = $state('');
	let contacts = $state<string[]>([]);
	let useExisting = $state<boolean | null>(null);
	let message = $state('');
	const mutator = createMutator();

	// Each time it opens: nothing typed yet, DC and MS people ticked, no answer about a same-named client yet.
	$effect(() => {
		if (!open) return;
		projectName = '';
		contacts = preselected(check.people);
		useExisting = null;
		message = '';
	});

	const form = $derived({ projectName, contacts, useExisting });
	const ready = $derived(canSave(form, !!existing));

	function toggle(id: string) {
		contacts = contacts.includes(id) ? contacts.filter((c) => c !== id) : [...contacts, id];
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		if (!ready) {
			message = missing(form, !!existing) ?? '';
			return;
		}
		const result = await mutator.run<{ project_id: string; client_company_id: string }>(
			() => postJson(fetch, '/api/sales/onboard', requestBody(companyId, form, check)),
			{
				messages: ONBOARD_MESSAGES,
				done: `${check.company_name} onboarded`,
				onOk: async (data) => {
					open = false;
					if (data?.project_id) ondone?.(data.project_id);
					// The company is a client now: its one page shows it (the same address, or the client it was merged into).
					if (data?.client_company_id) await goto(afterOnboard(data.client_company_id), { invalidateAll: true });
				}
			}
		);
		message = messageOf(result);
	}
</script>

<Dialog bind:open title="Mark {check.company_name} onboarded" size="md" dismissible={!mutator.busy}>
	<form onsubmit={save} novalidate>
		<p class="lead">
			{check.is_client ? `This adds a draft project to ${check.company_name}.` : `This makes ${check.company_name} a client with a draft project.`} Nobody is invited yet.
		</p>
		<Field label="Project name">
			{#snippet children(a)}
				<input class="input" bind:value={projectName} maxlength="120" autocomplete="off" {...a.input} />
			{/snippet}
		</Field>
		<fieldset class="contacts">
			<legend class="label">Client contacts</legend>
			{#each check.people as p (p.id)}
				<label class="contact">
					<input type="checkbox" checked={contacts.includes(p.id)} onchange={() => toggle(p.id)} />
					<span>{p.name}</span>
					<span class="muted">{[p.email, p.phone].filter(Boolean).join(', ')}</span>
				</label>
			{/each}
		</fieldset>
		{#if existing}
			<fieldset class="contacts existing" data-testid="same-name-client">
				<legend class="label">{existingText(existing)}</legend>
				<label class="contact">
					<input type="radio" name="same-company" checked={useExisting === true} onchange={() => (useExisting = true)} data-testid="same-company" />
					<span>{SAME_COMPANY}</span>
				</label>
				<label class="contact">
					<input type="radio" name="same-company" checked={useExisting === false} onchange={() => (useExisting = false)} data-testid="different-company" />
					<span>{DIFFERENT_COMPANY}</span>
				</label>
			</fieldset>
		{/if}
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>
				{mutator.busy ? 'Saving' : 'Mark onboarded'}
			</button>
		</div>
	</form>
</Dialog>

<style>
	.lead {
		margin: 0 0 var(--space-4);
		color: var(--text);
	}
	.contacts {
		border: 0;
		padding: 0;
		margin: var(--space-4) 0;
		display: grid;
		gap: var(--space-2);
	}
	/* The kit's field label (UI audit 23 Dec, no. 75). */
	.contacts > legend {
		margin-bottom: var(--space-1);
		padding: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	/* The box on its name's line, not above it (UI audit 23 Dec, no. 73). */
	.contact {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		color: var(--text-strong);
	}
	.existing {
		margin-top: 0;
		margin-bottom: var(--space-4);
	}
	.muted {
		color: var(--text-2);
	}
</style>
