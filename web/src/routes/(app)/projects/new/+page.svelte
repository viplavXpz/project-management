<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { ownPlace } from '$lib/shell/items';
	import { postJson } from '$lib/api/client';
	import { companyLabel, matchCompany } from '$lib/companies/list';
	import { istToday, rowDay } from '$lib/format';
	import { acceptFor } from '$lib/upload/plan';
	import { formatBytes } from '$lib/media/format';
	import { keepBrief } from '$lib/studio/pending-brief';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import SuggestInput from '$lib/ui/SuggestInput.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import type { components } from '$lib/api/schema';

	const SEND_MODES = [
		{ value: 'any_member', label: 'Anyone at the client (default)' },
		{ value: 'client_lead_only', label: 'Only client leads' }
	];

	let { data } = $props();
	const back = $derived(page.data.me ? ownPlace(page.data.me) : { label: 'Home', href: '/' });

	const mutator = createMutator();
	// Empty by default, always: the wrong client is the worst slip in a confidential product.
	let client = $state('');
	// The AI helper's Edit link may bring a name (`?name=`): only the name, the rest stays empty.
	let name = $state(untrack(() => page.url.searchParams.get('name')?.slice(0, 120) ?? ''));
	let delivery = $state('');
	let person = $state('');
	let contact = $state('');
	// The last used template, changed behind "Change".
	let templateId = $state(
		untrack(() => [...data.templates].filter((t) => t.last_used_at).sort((a, b) => (b.last_used_at! > a.last_used_at! ? 1 : -1))[0]?.id ?? data.templates[0]?.id ?? '')
	);
	let rounds = $state<number | null>(3);
	let sendMode = $state('any_member');
	let jobType = $state('');
	let more = $state(false);
	let files = $state<File[]>([]);
	let picker = $state<HTMLInputElement>();
	let over = $state(false);
	let tried = $state(false);
	/** The contact field was left with something in it: say at once if it cannot be reached. */
	let contactSeen = $state(false);
	let message = $state('');
	// Disabled until interactive: a native submit would put what was typed into the URL.
	let ready = $state(false);
	onMount(() => (ready = true));

	const known = $derived(matchCompany(data.companies, client));
	const template = $derived(data.templates.find((t) => t.id === templateId));
	const roundsOk = $derived(rounds !== null && Number.isInteger(rounds) && rounds >= 0 && rounds <= 20);
	const contactOk = $derived.by(() => {
		const v = contact.trim();
		return v.includes('@') ? /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(v) : v.replace(/\D/g, '').length >= 7;
	});
	const withPerson = $derived(person.trim() !== '' || contact.trim() !== '');
	const errors = $derived({
		client: client.trim() ? '' : 'Type the client’s name.',
		name: name.trim() ? '' : 'Enter a project name.',
		delivery: delivery ? '' : 'Choose the delivery date.',
		person: withPerson && !person.trim() ? "Enter the person's name." : '',
		contact: withPerson && !contactOk ? 'Enter an email address, or a real WhatsApp number with the country code.' : '',
		rounds: roundsOk ? '' : 'Enter a whole number from 0 to 20.'
	});
	const sendText = $derived(sendMode === 'any_member' ? 'Anyone at the client' : 'Only client leads');
	/** What is still missing, said before the button is pressed. */
	const missing = $derived(
		[client.trim() ? '' : 'a client', name.trim() ? '' : 'a project name', delivery ? '' : 'a delivery date'].filter(Boolean)
	);

	function take(list: FileList | null | undefined) {
		if (list) files = [...files, ...list];
		if (picker) picker.value = '';
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		tried = true;
		message = '';
		if (errors.rounds) more = true;
		if (Object.values(errors).some(Boolean)) {
			await tick();
			document.querySelector<HTMLElement>('main [aria-invalid="true"]')?.focus();
			return;
		}
		const result = await mutator.run<components['schemas']['CreatedProject']>(
			() =>
				postJson(fetch, '/api/projects', {
					...(known ? { company_id: known.id } : { company_name: client.trim() }),
					name: name.trim(),
					delivery_date: delivery,
					job_type: jobType.trim() || undefined,
					round_limit: rounds,
					feedback_send_mode: sendMode,
					template_id: templateId || undefined,
					client_person: withPerson ? { name: person.trim(), contact: contact.trim() } : undefined
				}),
			{
				invalidate: false,
				messages: {
					not_found: 'You may not create this project or invite someone to it.',
					invalid_identifier: 'Enter an email address, or a real WhatsApp number with the country code.',
					invalid_display_name: "Enter the person's name."
				},
				done: (d) =>
					[
						'Project created. Nothing is sent yet.',
						d?.warnings.includes('delivery_too_soon') ? 'There are few working days until the delivery: check the dates.' : '',
						d?.warnings.includes('delivery_not_working_day') ? `${rowDay(delivery)} is not a working day.` : ''
					]
						.filter(Boolean)
						.join(' '),
				onOk: async (d) => {
					if (!d) return;
					keepBrief(d.id, files);
					await invalidateAll();
					await goto(`/projects/${d.id}`);
				}
			}
		);
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>New project · Xperienz</title>
</svelte:head>

<div class="narrow">
	<PageHeader title="New project" parent={back} />
	<form class="ui-form" onsubmit={create} oninput={() => (message = '')} novalidate>
		<Field label="Company" width="full" error={tried ? errors.client : ''} hint={client.trim() ? (known ? (known.client_since ? `Existing client: ${known.name}` : `${known.name} is a prospect: it becomes a client`) : `New client: ${client.trim()} will be created`) : 'Pick a company from the list, or type a new name to add one.'}>
			{#snippet children(a)}
				<SuggestInput bind:value={client} options={data.companies.map(companyLabel)} maxlength={120} placeholder="Search or add a company" {...a.input} />
			{/snippet}
		</Field>
		<Field label="Project name" width="full" error={tried ? errors.name : ''}>
			{#snippet children(a)}<input class="input" type="text" maxlength="120" autocomplete="off" bind:value={name} {...a.input} />{/snippet}
		</Field>
		<Field label="Delivery date" width="full" error={tried ? errors.delivery : ''}>
			{#snippet children(a)}<DatePicker bind:value={delivery} label="Delivery date" min={istToday()} holidays={data.holidays} onValueChange={() => (message = '')} {...a.kit} />{/snippet}
		</Field>
		{#if data.canInvite}
			<Field label="Client person's name" optional width="full" error={tried ? errors.person : ''}>
				{#snippet children(a)}<input class="input" type="text" maxlength="200" autocomplete="off" bind:value={person} {...a.input} />{/snippet}
			</Field>
			<Field
				label="Their email or WhatsApp number"
				optional
				width="full"
				error={tried || contactSeen ? errors.contact : ''}
				hint={contact.trim() && contactOk ? (contact.includes('@') ? 'We will email this person when you send the plan.' : 'We will message this number on WhatsApp when you send the plan.') : 'An email address, or a WhatsApp number with the country code.'}
			>
				{#snippet children(a)}<input class="input" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" bind:value={contact} onblur={() => (contactSeen = contact.trim() !== '')} {...a.input} />{/snippet}
			</Field>
		{/if}

		{#if more}
			<Field label="Plan template" width="full">
				{#snippet children(a)}
					<Select bind:value={templateId} options={[{ value: '', label: 'No plan template' }, ...data.templates.map((t) => ({ value: t.id, label: t.name }))]} onValueChange={() => (message = '')} {...a.kit} />
				{/snippet}
			</Field>
			<Field
				label="Review rounds included"
				width="full"
				error={errors.rounds}
				hint={rounds === 0
					? 'Every review round needs your OK: each send arrives as an extra round for a Lead Artist to accept.'
					: 'Past this, a send arrives as an extra round for a Lead Artist to accept or decline.'}
			>
				{#snippet children(a)}<input class="input" type="number" min="0" max="20" step="1" inputmode="numeric" bind:value={rounds} {...a.input} />{/snippet}
			</Field>
			<Field label="Who can send feedback" width="full">
				{#snippet children(a)}
					<Select bind:value={sendMode} options={SEND_MODES} onValueChange={() => (message = '')} {...a.kit} />
				{/snippet}
			</Field>
			<Field label="Kind of project" optional width="full">
				{#snippet children(a)}<input class="input" type="text" maxlength="60" autocomplete="off" bind:value={jobType} {...a.input} />{/snippet}
			</Field>
		{:else}
			<div class="defaults" role="group" aria-labelledby="defaults-h">
				<div class="defaults-head">
					<h2 id="defaults-h">Plan and review rounds</h2>
					<button type="button" class="btn quiet small" aria-label="Change these: plan template, review rounds and who can send" onclick={() => (more = true)}>Change these</button>
				</div>
				<dl>
					<div><dt>Plan template</dt><dd>{template ? template.name : 'No plan template'}</dd></div>
					<div><dt>Review rounds included</dt><dd>{rounds ?? 0}</dd></div>
					<div><dt>Who can send feedback</dt><dd>{sendText}</dd></div>
				</dl>
			</div>
		{/if}

		<div
			class="drop"
			class:over
			role="group"
			aria-label="Brief"
			ondragover={(e) => {
				e.preventDefault();
				over = true;
			}}
			ondragleave={() => (over = false)}
			ondrop={(e) => {
				e.preventDefault();
				over = false;
				take(e.dataTransfer?.files);
			}}
		>
			<span class="drop-hint">Drop the brief files here, or</span>
			<button type="button" class="btn quiet small" disabled={!ready} onclick={() => picker?.click()}>Add brief files</button>
			<input bind:this={picker} type="file" multiple hidden accept={acceptFor('brief')} data-testid="brief-files" onchange={(e) => take(e.currentTarget.files)} />
		</div>
		{#if files.length > 0}
			<ul aria-label="Brief files">
				{#each files as f, i (`${f.name}-${i}`)}
					<li>
						<span>{f.name}, {formatBytes(f.size)}</span>
						<button type="button" class="btn quiet small" aria-label="Remove {f.name}" onclick={() => (files = files.filter((_, j) => j !== i))}>Remove</button>
					</li>
				{/each}
			</ul>
			<p class="small">Everyone on the project, the client included, sees these under their own file names.</p>
		{/if}

		<FormMessage {message} />
		<p class="actions end">
			<button class="btn" type="submit" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined}>{mutator.busy ? 'Creating' : 'Create'}</button>
			<span class="note" data-testid="create-note">
				{#if missing.length > 0}Still needed: {missing.join(', ')}.{:else}The client is told nothing until you send the plan.{/if}
			</span>
		</p>
	</form>
</div>

<style>
	/* Narrow, on the page's left edge like every page (review 3.1). */
	.narrow {
		max-width: 32rem;
		/* On a phone the bottom bar never covers Create. */
		padding-bottom: var(--bottom-bar-space, 0px);
	}
	form :global(.fld + .fld) {
		margin: 0;
	}
	.end {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-2);
		margin: 0;
	}
	.end {
		gap: var(--space-3);
	}
	.note {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* The job's kind, rounds and who can send are decisions: a labelled block of their own, not a note between fields. */
	.defaults {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
	}
	.defaults-head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.defaults h2 {
		margin: 0;
		font: var(--t-label);
		color: var(--text-strong);
	}
	dl {
		display: grid;
		gap: var(--space-1);
		margin: 0;
	}
	dl > div {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: 0 var(--space-3);
	}
	dt {
		color: var(--text-2);
	}
	dd {
		margin: 0;
		color: var(--text-strong);
	}
	/* "Drop here" means nothing on a phone. */
	@media (max-width: 767px) {
		.drop-hint {
			display: none;
		}
		.drop {
			justify-content: flex-start;
		}
	}
	.drop {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border: 1px dashed var(--control-line);
		border-radius: var(--radius-input);
		color: var(--text-strong);
	}
	.over {
		background: var(--surface-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	.small {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
