<script lang="ts">
	// Owner: lane A. The company page: its details, its people, and the way to onboard it (lane H).
	import { companyPatcher } from '$lib/sales/people/api';
	import { PEOPLE_MESSAGES } from '$lib/sales/people/messages';
	import CompanyPeople from '$lib/sales/people/CompanyPeople.svelte';
	import OnboardButton from '$lib/sales/lead/OnboardButton.svelte';
	import MoveDialog from '$lib/sales/people/MoveDialog.svelte';
	import { canAssign, ownerText } from '$lib/sales/people/assign';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	const mutator = provideMutator();
	const company = $derived(data.company);
	const patcher = $derived(companyPatcher(company.id, () => company.updated_at));
	const field = (name: string) => (value: string) => patcher.patch({ [name]: value });
	// The lead sees who has the company and moves it by hand (design §9.2).
	const canMove = $derived(canAssign(data.me));
	let moving = $state(false);
	const owner = $derived(canMove ? `Owner: ${ownerText(company)}` : company.owner_name ? `Owner: ${company.owner_name}` : '');
	const meta = $derived([company.segment, company.location, owner].filter(Boolean).join(' · '));

	// The title is the name (UI redesign: the page has no Name field). It is changed from the "…"
	// menu, so nobody loses the way to rename a company.
	let onboardEntry = $state<{ label: string; onselect: () => void } | null>(null);
	let renaming = $state(false);
	let nameDraft = $state('');
	let nameMessage = $state('');
	function startRename() {
		nameDraft = company.name;
		nameMessage = '';
		renaming = true;
	}
	async function rename(event: SubmitEvent) {
		event.preventDefault();
		const r = await mutator.run(() => patcher.patch({ name: nameDraft.trim() }), {
			done: `Renamed to ${nameDraft.trim()}`,
			messages: PEOPLE_MESSAGES,
			onOk: () => {
				renaming = false;
			}
		});
		nameMessage = messageOf(r);
	}
</script>

<svelte:head><title>{company.name} · Sales</title></svelte:head>

<PageHeader title={company.name} {meta} parent={{ label: 'Companies', href: '/sales/companies' }} menu={[{ label: 'Rename company…', onselect: startRename }, ...(onboardEntry ? [onboardEntry] : [])]}>
	{#snippet side()}
		{#if canMove}
			<button type="button" class="btn quiet" onclick={() => (moving = true)} data-testid="company-move">Change owner</button>
		{/if}
		<OnboardButton companyId={company.id} onentry={(e) => (onboardEntry = e)} />
	{/snippet}
</PageHeader>

{#if canMove}
	<MoveDialog bind:open={moving} title="Change owner of {company.name}" companyIds={[company.id]} />
{/if}

<Dialog bind:open={renaming} title="Rename company" size="sm" dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={rename} novalidate>
		<Field label="Company name">
			{#snippet children(a)}<input class="input" type="text" maxlength="200" bind:value={nameDraft} {...a.input} data-testid="company-rename" />{/snippet}
		</Field>
		<FormMessage message={nameMessage} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (renaming = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy || !nameDraft.trim() ? 'true' : undefined} data-testid="company-rename-save">Save name</button>
		</div>
	</form>
</Dialog>

<dl class="fields">
	<div><dt>Website</dt><dd><InlineEdit as="text" label="Website" value={company.website ?? ''} required={false} placeholder="Add website" save={field('website')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div><dt>Location</dt><dd><InlineEdit as="text" label="Location" value={company.location ?? ''} required={false} placeholder="Add location" save={field('location')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div><dt>Segment</dt><dd><InlineEdit as="text" label="Segment" value={company.segment ?? ''} required={false} placeholder="Add segment" save={field('segment')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div class="wide"><dt>Notes</dt><dd><InlineEdit as="text" label="Notes" value={company.notes ?? ''} required={false} placeholder="Add note" save={field('notes')} messages={PEOPLE_MESSAGES} /></dd></div>
</dl>

<CompanyPeople people={company.people} companyId={company.id} companyName={company.name} />

<style>
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(13rem, 1fr));
		gap: var(--space-3) var(--space-4);
		margin: 0 0 var(--space-6);
	}
	.wide {
		grid-column: 1 / -1;
	}
	dt {
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	/* Each detail is a quiet field: a box that shows it can be written in, and a "+" while it is empty. */
	dd {
		margin: 0;
		padding: 0 var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-s);
		overflow-wrap: anywhere;
	}
	dd:hover,
	dd:focus-within {
		border-color: var(--control-line);
	}
	dd :global(.rest.none > span) {
		text-decoration: none;
	}
	dd :global(.rest.none > span::before) {
		content: '+ ';
	}
	@media (max-width: 767px) {
		/* On a phone the empty details are one row, not four stacked prompts. */
		.fields {
			grid-template-columns: 1fr;
		}
	}
</style>
