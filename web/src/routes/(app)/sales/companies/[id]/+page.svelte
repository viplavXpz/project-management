<script lang="ts">
	// Owner: lane A. The company page: its details, its people, and the way to onboard it (lane H).
	import { companyPatcher } from '$lib/sales/people/api';
	import { PEOPLE_MESSAGES } from '$lib/sales/people/messages';
	import CompanyPeople from '$lib/sales/people/CompanyPeople.svelte';
	import OnboardButton from '$lib/sales/lead/OnboardButton.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();
	const company = $derived(data.company);
	const patcher = $derived(companyPatcher(company.id, () => company.updated_at));
	const field = (name: string) => (value: string) => patcher.patch({ [name]: value });
	const meta = $derived([company.segment, company.location, company.owner_name ? `Owner: ${company.owner_name}` : ''].filter(Boolean).join(' · '));
</script>

<svelte:head><title>{company.name} · Sales</title></svelte:head>

<PageHeader title={company.name} {meta} parent={{ label: 'Companies', href: '/sales/companies' }}>
	{#snippet side()}
		<OnboardButton companyId={company.id} />
	{/snippet}
</PageHeader>

<dl class="fields">
	<div><dt>Name</dt><dd><InlineEdit as="text" label="Company name" value={company.name} save={field('name')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div><dt>Website</dt><dd><InlineEdit as="text" label="Website" value={company.website ?? ''} required={false} placeholder="Add a website" save={field('website')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div><dt>Location</dt><dd><InlineEdit as="text" label="Location" value={company.location ?? ''} required={false} placeholder="Add a location" save={field('location')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div><dt>Segment</dt><dd><InlineEdit as="text" label="Segment" value={company.segment ?? ''} required={false} placeholder="Add a segment" save={field('segment')} messages={PEOPLE_MESSAGES} /></dd></div>
	<div><dt>Notes</dt><dd><InlineEdit as="text" label="Notes" value={company.notes ?? ''} required={false} placeholder="Add a note" save={field('notes')} messages={PEOPLE_MESSAGES} /></dd></div>
</dl>

<h2>People</h2>
<CompanyPeople people={company.people} companyId={company.id} companyName={company.name} />

<style>
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
		gap: var(--space-3) var(--space-6);
		margin: 0 0 var(--space-6);
	}
	dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-strong);
	}
</style>
