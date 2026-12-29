<script lang="ts">
	// The one company page: a prospect and a client are the same record. What it shows depends on
	// what the server sent: People and Sales only to who reads the sales part; Projects to everyone;
	// "Who can sign in" to who manages clients.
	import { goto } from '$app/navigation';
	import { COMPANY_PAGE_MESSAGES, companyPatcher } from '$lib/companies/api';
	import { SECTION_TITLE, sections, stageText } from '$lib/companies/company';
	import CompanyProjects from '$lib/companies/CompanyProjects.svelte';
	import { keepOf } from '$lib/companies/merge';
	import MergeDialog from '$lib/companies/MergeDialog.svelte';
	import MergePicker from '$lib/companies/MergePicker.svelte';
	import SignInPeople from '$lib/companies/SignInPeople.svelte';
	import OnboardButton from '$lib/sales/lead/OnboardButton.svelte';
	import CompanyPeople from '$lib/sales/people/CompanyPeople.svelte';
	import MoveDialog from '$lib/sales/people/MoveDialog.svelte';
	import { canAssign } from '$lib/sales/people/assign';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_RIGHT } from '$lib/ui/icons';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { countryNameOf, countryOptions } from '$lib/sales/people/local-time';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	let { data } = $props();
	const mutator = provideMutator();
	const company = $derived(data.company);
	const shown = $derived(sections(company, data.me));
	const patcher = $derived(companyPatcher(company.id, () => company.updated_at));
	const detail = (name: string) => (value: string) => patcher.patch({ [name]: value });
	const salesField = (name: string) => (value: string) => patcher.patchSales({ [name]: value });
	const readsSales = $derived(!!company.sales);
	const parent = $derived(
		readsSales ? { label: 'Companies', href: '/sales/companies' } : (data.me.studio_caps ?? []).includes('project.create') ? { label: 'Client companies', href: '/settings/clients' } : undefined
	);

	// ---- rename ----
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
			messages: COMPANY_PAGE_MESSAGES,
			onOk: () => {
				renaming = false;
			}
		});
		nameMessage = messageOf(r);
	}

	// ---- merge: choose the other company, then the dialog says what moves ----
	let picking = $state(false);
	let merging = $state(false);
	let pair = $state<{ keep: { id: string; name: string }; remove: { id: string; name: string } }>({ keep: { id: '', name: '' }, remove: { id: '', name: '' } });
	function chosen(other: { id: string; name: string; client_since?: string | null }) {
		type Side = { id: string; name: string; client_since?: string | null };
		const mine: Side = { id: company.id, name: company.name, client_since: company.client_since };
		const keep = keepOf<Side>(mine, other);
		const remove = keep === mine ? other : mine;
		pair = { keep: { id: keep.id, name: keep.name }, remove: { id: remove.id, name: remove.name } };
		merging = true;
	}
	// A page that was merged away is gone: go to the company that stays.
	const merged = async (keepId: string) => {
		if (keepId !== company.id) await goto(`/companies/${keepId}`, { invalidateAll: true });
	};

	// ---- the lead hands everyone at the company to one rep ----
	let moving = $state(false);
	const canMove = $derived(canAssign(data.me) && readsSales);

	let onboardEntry = $state<{ label: string; onselect: () => void } | null>(null);
	const menu = $derived<MenuEntry[]>([
		...(company.can.rename ? [{ label: 'Rename company…', onselect: startRename }] : []),
		...(company.can.merge ? [{ label: 'Merge with another company…', onselect: () => (picking = true) }] : []),
		...(onboardEntry ? [onboardEntry] : [])
	]);

	const hasDetails = $derived(
		company.can.edit_details || !!company.website || !!company.location || !!company.country || !!company.linkedin_url || !!company.phone || !!company.founded_year
	);
	// The details fold to one line of what is filled in, so the leads start higher. Open per
	// company: going to another one starts folded.
	let openFor = $state('');
	const detailsOpen = $derived(openFor === company.id);
	const facts = $derived(
		[
			company.website,
			company.location,
			countryNameOf(company.country) || company.country,
			company.linkedin_url ? 'LinkedIn' : '',
			company.phone,
			company.founded_year ? `Founded ${company.founded_year}` : ''
		]
			.filter(Boolean)
			.join(' · ')
	);
	// The country (17 Dec: the record, the Companies table and the PATCH had it, the page did
	// not), chosen by its name from the list as on Edit lead; saved on a choice. A refused change
	// shows the country held again.
	const countries = $derived(countryOptions(company.country));
	let countryDraw = $state(0);
	async function setCountry(code: string) {
		if (!code || code === company.country) return;
		const r = await mutator.run(() => patcher.patch({ country: code }), { done: 'Country changed', messages: COMPANY_PAGE_MESSAGES });
		if (r.status !== 'ok') countryDraw++;
	}

	/** The founded year as typed: a year, empty to clear; anything else the server refuses
	 *  (`invalid_founded_year`, said under the field). */
	const founded = (v: string) => {
		const t = v.trim();
		return patcher.patch({ founded_year: t === '' ? null : /^\d{4}$/.test(t) ? Number(t) : -1 });
	};
</script>

<svelte:head><title>{company.name} · Xperienz</title></svelte:head>

<PageHeader title={company.name} {parent} {menu}>
	{#snippet status()}<Status kind="neutral" text={stageText(company)} testid="company-stage" />{/snippet}
	{#snippet side()}
		{#if canMove}
			<button type="button" class="btn quiet" onclick={() => (moving = true)} data-testid="company-move">Move everyone at this company</button>
		{/if}
		{#if readsSales}<OnboardButton companyId={company.id} onentry={(e) => (onboardEntry = e)} />{/if}
	{/snippet}
</PageHeader>

{#if canMove}
	<MoveDialog bind:open={moving} title="Move everyone at {company.name}" description="Everyone at the company moves to the rep you choose." companyIds={[company.id]} />
{/if}

{#if company.can.rename}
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
{/if}

{#if company.can.merge}
	<MergePicker bind:open={picking} company={{ id: company.id, name: company.name }} onpick={chosen} />
	<MergeDialog bind:open={merging} keep={pair.keep} remove={pair.remove} onmerged={merged} />
{/if}

{#if hasDetails}
	<div class="details">
		<button type="button" class="btn text fold" aria-expanded={detailsOpen} aria-controls="company-details-body" onclick={() => (openFor = detailsOpen ? '' : company.id)} data-testid="company-details-toggle">
			<Icon path={detailsOpen ? CHEVRON_DOWN : CHEVRON_RIGHT} size={16} />
			<span>Details</span>
			<span class="facts" title={facts}>{facts || 'Nothing filled in yet'}</span>
		</button>
		<div id="company-details-body" hidden={!detailsOpen}>
		<dl class="fields" data-testid="company-details">
			<div>
				<dt>Website</dt>
				<dd><InlineEdit as="text" label="Website" value={company.website ?? ''} required={false} placeholder="Add website" readonly={!company.can.edit_details} save={detail('website')} messages={COMPANY_PAGE_MESSAGES} /></dd>
			</div>
			<div>
				<dt>Location</dt>
				<dd><InlineEdit as="text" label="Location" value={company.location ?? ''} required={false} placeholder="Add location" readonly={!company.can.edit_details} save={detail('location')} messages={COMPANY_PAGE_MESSAGES} /></dd>
			</div>
			<div>
				<dt>Country</dt>
				<dd class:plain={company.can.edit_details}>
					{#if company.can.edit_details}
						{#key countryDraw}
							<Select label="Country" value={company.country ?? ''} options={countries} placeholder="Add country" onValueChange={setCountry} testid="company-country" />
						{/key}
					{:else}
						<span data-testid="company-country">{countryNameOf(company.country) || company.country || ''}</span>
					{/if}
				</dd>
			</div>
			<!-- Apollo's free facts (16 Dec), or a person's own: a person's value is never replaced by an import. -->
			<div>
				<dt>LinkedIn</dt>
				<dd><InlineEdit as="text" label="Company LinkedIn" value={company.linkedin_url ?? ''} required={false} placeholder="Add LinkedIn" readonly={!company.can.edit_details} save={detail('linkedin_url')} messages={COMPANY_PAGE_MESSAGES} testid="company-linkedin" /></dd>
			</div>
			<div>
				<dt>Phone</dt>
				<dd><InlineEdit as="text" label="Company phone" value={company.phone ?? ''} required={false} placeholder="Add phone" readonly={!company.can.edit_details} save={detail('phone')} messages={COMPANY_PAGE_MESSAGES} testid="company-phone" /></dd>
			</div>
			<div>
				<dt>Founded</dt>
				<dd><InlineEdit as="text" label="Founded year" value={company.founded_year ? String(company.founded_year) : ''} required={false} maxlength={4} placeholder="Add year" readonly={!company.can.edit_details} save={founded} messages={COMPANY_PAGE_MESSAGES} testid="company-founded" /></dd>
			</div>
		</dl>
		</div>
	</div>
{/if}

{#each shown as section (section)}
	{#if section === 'people'}
		<CompanyPeople
			people={(data.people?.people ?? []).map((p) => ({ id: p.id, name: p.name, job_title: p.job_title || '–', status: '', status_label: p.status_label, main_phone: p.main_phone ?? null, follow_up_on: p.follow_up_on ?? null, owner_name: (p as { owner_name?: string | null }).owner_name ?? null, lane: (p as { lane?: string }).lane, parked: (p as { parked?: boolean }).parked }))}
			alsoHere={data.people?.also_here ?? []}
			companyId={company.id}
			companyName={company.name}
		/>
	{:else if section === 'sales' && company.sales}
		<section class="sales" aria-labelledby="sales-h" data-testid="company-sales">
			<h2 id="sales-h" class="section-h">{SECTION_TITLE.sales}</h2>
			<dl class="fields">
				<div>
					<dt>Industry (segment)</dt>
					<dd><InlineEdit as="text" label="Industry (segment)" value={company.sales.segment ?? ''} required={false} placeholder={company.industry ? `${company.industry} (from Apollo)` : 'Add industry'} readonly={!company.can.edit_sales} save={salesField('segment')} messages={COMPANY_PAGE_MESSAGES} testid="company-industry" /></dd>
					{#if company.industry}<p class="from" data-testid="company-industry-apollo">Apollo says {company.industry}. What you type here is shown instead.</p>{/if}
				</div>
				<div>
					<dt>Sub-segment</dt>
					<dd><InlineEdit as="text" label="Sub-segment" value={company.sales.sub_segment ?? ''} required={false} placeholder="Add sub-segment" readonly={!company.can.edit_sales} save={salesField('sub_segment')} messages={COMPANY_PAGE_MESSAGES} /></dd>
				</div>
				<div class="wide">
					<dt>Notes</dt>
					<dd><InlineEdit as="text" label="Notes" value={company.sales.notes ?? ''} required={false} placeholder="Add note" readonly={!company.can.edit_sales} save={salesField('notes')} messages={COMPANY_PAGE_MESSAGES} /></dd>
				</div>
			</dl>
		</section>
	{:else if section === 'projects'}
		<CompanyProjects projects={data.projects} companyName={company.name} />
	{:else if section === 'sign_in'}
		<SignInPeople projects={data.projects} />
	{/if}
{/each}

<style>
	/* A section of its own: the room between sections, not flush on the Leads list above it (UI
	   audit 23 Dec, no. 31). */
	.sales {
		margin: var(--space-7) 0 var(--space-6);
	}
	/* A section's heading, as Leads and Projects have (round 4, ui no. 21: "Sales" looked like a
	   field label). */
	.section-h {
		margin: 0 0 var(--space-3);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.details {
		margin: 0 0 var(--space-4);
	}
	.fold {
		display: flex;
		justify-content: flex-start;
		gap: var(--space-2);
		max-width: 100%;
		padding-inline: 0;
		text-decoration: none;
	}
	.fold :global(svg) {
		flex: none;
	}
	.facts {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-weight: 400;
		color: var(--text-2);
	}
	.details .fields {
		margin: var(--space-2) 0 0;
	}
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(13rem, 1fr));
		gap: var(--space-3) var(--space-4);
		margin: 0 0 var(--space-6);
	}
	.wide {
		grid-column: 1 / -1;
	}
	.from {
		margin: var(--space-1) 0 0;
		font: var(--t-tiny);
		color: var(--text-2);
	}
	dt {
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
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
	/* A select brings its own box: no second one round it. */
	dd.plain {
		padding: 0;
		border: 0;
	}
	dd :global(.rest.none > span) {
		text-decoration: none;
	}
	/* "Add website": the kit's plus, drawn as a mask (not a typed "+": UI audit 24 Dec, no. 20). */
	dd :global(.rest.none > span::before) {
		content: '';
		display: inline-block;
		width: 14px;
		height: 14px;
		margin-inline-end: var(--space-1);
		vertical-align: -2px;
		background: currentColor;
		-webkit-mask: var(--icon-plus) center / contain no-repeat;
		mask: var(--icon-plus) center / contain no-repeat;
	}
	/* Windows contrast themes drop background colours, so the masked plus vanished (round 3, ux
	   no. 1): paint it in the theme's own text colour. */
	@media (forced-colors: active) {
		dd :global(.rest.none > span::before) {
			background: CanvasText;
			forced-color-adjust: none;
		}
	}
	@media (max-width: 767px) {
		.fields {
			grid-template-columns: 1fr;
		}
	}
</style>
