<script lang="ts">
	/**
	 * Add lead (refreshed 17 Dec 2026, ux-review/outdated-17-dec): what the lead page shows and a
	 * rep often knows when adding, in one form and one save. Name is the only required field.
	 *
	 * - Company: picked from the matches, or an explicit new one (review 9.3), whose website and
	 *   location can be given at once. A new name near one the studio has is asked about under
	 *   the field ("Looks like Nord Home. Use that?").
	 * - The numbers (the first is the main one), email, LinkedIn.
	 * - The sales lead and Admins: the Rep (default: nobody yet, the pool) and, under More details,
	 *   the List. A rep's own adds are theirs ("It will be your lead.").
	 * - The sales lead and Admins with Apollo set up: "Find their number and email with Apollo",
	 *   with the credits it may cost; it runs after Add, in the background.
	 * - The next action, as Set next action asks it (On, Do, Waiting for), and a first note.
	 * - More details: their location (sets country and local time), the source, the list.
	 *
	 * Each error stands under its own field (review 9.4); a doubtful number is asked about once
	 * ("Check it, or press Add anyway"); a number or email already yours names the lead right
	 * there; one another rep has names nobody. "Adding…" while it saves; typed work asks before it
	 * is thrown away.
	 */
	import { page } from '$app/state';
	import { api, postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import SuggestInput from '$lib/ui/SuggestInput.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { askToClose } from '$lib/ui/unsaved.svelte';
	import { fetchRefusal } from '$lib/sales/imports/apollo-fetch';
	import { repZone } from '../rep-zone';
	import { giveAnyway, otherMarketAsked } from '../other-market';
	import type { MarketRep } from '../market';
	import {
		ADDED_BY_HAND,
		MAX_NUMBERS,
		REP_POOL,
		addLeadDescription,
		addLeadPowers,
		apolloCostLine,
		apolloLabel,
		apolloWants,
		leadBody,
		repOptions,
		type ApolloRates
	} from './add-lead';
	import CompanyPicker from './CompanyPicker.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import NextActionGroup from './NextActionGroup.svelte';
	import type { NextAction } from './next-action';
	import { loadStatuses } from './statuses';

	let { open = $bindable(false), companyId, companyName, onsaved }: {
		open?: boolean;
		/** Add to this company: it is fixed and not asked for. */
		companyId?: string;
		companyName?: string;
		/** The new lead's id and name (the page opens it, or stays and says so). */
		onsaved: (id: string, name: string) => void;
	} = $props();

	type FieldKey = 'name' | 'company' | 'email' | 'phone' | 'linkedin' | 'note' | 'source' | 'location' | 'website' | 'companyLocation';

	const powers = $derived(addLeadPowers(page.data.me as { sales_caps?: string[] } | undefined));

	let name = $state('');
	let company = $state('');
	let pickedCompany = $state<{ id: string; name: string } | null>(null);
	let createCompany = $state(false);
	let companyMatches = $state(false);
	let website = $state('');
	let companyLocation = $state('');
	// The server found a company with a near name: asked under Company, once.
	let near = $state<{ id: string; name: string } | null>(null);
	let keepNewCompany = $state(false);
	let jobTitle = $state('');
	let phones = $state<string[]>(['']);
	let email = $state('');
	let linkedin = $state('');
	let location = $state('');
	let source = $state('');
	let note = $state('');
	let rep = $state(REP_POOL);
	let list = $state('');
	let nextOn = $state('');
	let nextTime = $state('');
	let nextAction = $state<NextAction>('call');
	let nextWaiting = $state('');
	let findWithApollo = $state(false);
	let more = $state(false);

	let error = $state('');
	let errors = $state<Partial<Record<FieldKey, string>>>({});
	let existing = $state<{ id: string; at: 'phone' | 'email' } | null>(null);
	let busy = $state(false);
	// The number was found not valid once: the next press adds it as typed.
	let phoneAsked = $state('');

	// What the form offers, read when it opens.
	let waitingOptions = $state<string[]>([]);
	let reps = $state<MarketRep[]>([]);
	let lists = $state<{ id: string; name: string }[]>([]);
	let sources = $state<string[]>([]);
	let rates = $state<ApolloRates | null>(null);

	const today = $derived(repZone.today());
	const newCompany = $derived(!companyId && !pickedCompany && company.trim() !== '' && (createCompany || !companyMatches));
	const mainPhone = $derived(phones[0]?.trim() ?? '');
	const anyway = $derived(phoneAsked !== '' && phoneAsked === mainPhone);
	const wants = $derived(apolloWants(powers.apollo ? rates : null, { email, phones }));
	const cost = $derived(apolloCostLine(rates, wants));
	const apolloShown = $derived(powers.apollo && !!rates?.set_up && cost !== '');
	const listOptions = $derived([{ value: '', label: 'No list' }, ...lists.map((l) => ({ value: l.id, label: l.name }))]);

	// Lane E hook-up (1.1): typed work asks before Escape, Back, Cancel or a reload throws it away.
	const typed = $derived(
		!busy &&
			([name, company, website, companyLocation, jobTitle, email, linkedin, location, source, note, nextOn, nextWaiting, ...phones].some((v) => v.trim() !== '') ||
				rep !== REP_POOL ||
				list !== '')
	);
	async function cancel() {
		if (!typed || (await askToClose())) open = false;
	}

	function reset() {
		name = company = website = companyLocation = jobTitle = email = linkedin = location = source = note = '';
		nextOn = nextTime = nextWaiting = phoneAsked = error = list = '';
		phones = [''];
		pickedCompany = near = existing = null;
		createCompany = keepNewCompany = findWithApollo = more = false;
		errors = {};
		nextAction = 'call';
		rep = REP_POOL;
	}

	async function read<T>(url: string): Promise<T | null> {
		try {
			const res = await api(fetch, url);
			return res.ok ? ((await res.json()) as T) : null;
		} catch {
			return null;
		}
	}

	$effect(() => {
		if (!open) return;
		void loadStatuses(fetch)
			.then((s) => (waitingOptions = s.waiting_for ?? []))
			.catch(() => {});
		void read<{ options: { label: string }[] }>('/api/sales/people/choices?table=people&column=source').then((c) => {
			sources = (c?.options ?? []).map((o) => o.label).filter((l) => l && l !== 'manual');
		});
		if (powers.assign) {
			void read<{ reps: MarketRep[] }>('/api/sales/reps').then((r) => (reps = r?.reps ?? []));
			void read<{ items: { id: string; name: string }[] }>('/api/sales/lists').then((r) => (lists = r?.items ?? []));
		}
		if (powers.apollo) void read<ApolloRates>('/api/sales/apollo/rates').then((r) => (rates = r));
	});

	$effect(() => {
		if (!open) reset();
	});

	// A change of the company's name asks about a near name afresh.
	$effect(() => {
		void company;
		near = null;
		keepNewCompany = false;
	});

	/** The field a refusal belongs to. */
	function fieldOf(code: string): FieldKey | null {
		if (code === 'invalid_name') return 'name';
		if (code === 'invalid_company_name' || code === 'one_company') return 'company';
		if (code === 'invalid_email') return 'email';
		if (code === 'invalid_phone' || code === 'phone_not_valid' || code === 'not_a_mobile' || code === 'unreachable_number' || code === 'country_code_needed' || code === 'too_many_phones') return 'phone';
		if (code === 'invalid_linkedin_url') return 'linkedin';
		if (code === 'invalid_note') return 'note';
		if (code === 'invalid_data_source') return 'source';
		if (code === 'invalid_location') return 'location';
		if (code === 'invalid_website') return 'website';
		if (code === 'invalid_company_location' || code === 'invalid_country') return 'companyLocation';
		return null;
	}

	function useNear() {
		if (!near) return;
		const n = near;
		pickedCompany = { id: n.id, name: n.name };
		company = n.name;
		createCompany = false;
		near = null;
		errors = { ...errors, company: undefined };
	}
	function keepNew() {
		keepNewCompany = true;
		near = null;
		errors = { ...errors, company: undefined };
	}

	function addNumber() {
		if (phones.length < MAX_NUMBERS) phones = [...phones, ''];
	}
	function removeNumber(i: number) {
		phones = phones.filter((_, j) => j !== i);
	}

	/** Apollo after Add: emails at once, numbers later through the webhook (in the background). */
	async function findAfter(id: string): Promise<string> {
		try {
			const res = await postJson(fetch, '/api/sales/apollo/fetch', { person_ids: [id], phones: wants.phone });
			if (res.ok) return '';
			const code = ((await res.json().catch(() => ({}))) as { error?: string }).error ?? '';
			return code === 'nothing_to_find' ? 'Apollo needs their LinkedIn to find them.' : fetchRefusal(code);
		} catch {
			return 'Apollo could not be asked.';
		}
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		error = '';
		errors = {};
		existing = null;
		if (!name.trim()) {
			errors = { name: PEOPLE_MESSAGES.invalid_name };
			return;
		}
		// Companies like the typed name exist: one of them, or an explicit new one (review 9.3).
		if (!companyId && company.trim() && !pickedCompany && !createCompany && companyMatches) {
			errors = { company: `Pick a company from the list, or choose Create new company “${company.trim()}”.` };
			return;
		}
		if (near) {
			errors = { company: `Use ${near.name}, or keep ${company.trim()} as a new company.` };
			return;
		}
		busy = true;
		const asked = name.trim();
		try {
			const body = leadBody(
				{
					name,
					companyId,
					picked: pickedCompany,
					company: newCompany ? company : pickedCompany ? '' : company,
					website: newCompany ? website : '',
					companyLocation: newCompany ? companyLocation : '',
					checkCompany: !keepNewCompany,
					jobTitle,
					phones,
					checkPhones: !anyway,
					email,
					linkedin,
					location,
					source,
					note,
					next: { on: nextOn, time: nextTime, action: nextAction, waitingFor: nextWaiting },
					rep,
					list
				},
				powers
			);
			let res = await postJson(fetch, '/api/sales/people', body);
			// The SDR chosen works the other market (or none yet): the server's question, then the
			// same lead again with the yes. "No" adds nothing and leaves the form as it is.
			const question = await otherMarketAsked(res);
			if (question) {
				if (!(await giveAnyway(question))) return;
				res = await postJson(fetch, '/api/sales/people', { ...body, other_market_ok: true });
			}
			const data = (await res.json().catch(() => ({}))) as { id?: string; code?: string; error?: string; name?: string };
			if (res.ok && data.id) {
				// Apollo finds a lead added by hand by its LinkedIn address alone.
				const find = apolloShown && findWithApollo && linkedin.trim() !== '';
				const apolloWhy = find ? await findAfter(data.id) : '';
				if (apolloWhy) toast(`${asked} added. Apollo was not asked: ${apolloWhy}`, 'warning', 8000);
				else if (find) toast(wants.email && wants.phone ? 'Finding their number and email with Apollo.' : wants.phone ? 'Finding their number with Apollo.' : 'Finding their email with Apollo.');
				open = false;
				onsaved(data.id, asked);
				return;
			}
			const code = data.code ?? data.error ?? '';
			if (code === 'similar' && data.id && data.name) {
				near = { id: data.id, name: data.name };
				return;
			}
			if (code === 'phone_not_valid') phoneAsked = mainPhone;
			const message = PEOPLE_MESSAGES[code] ?? (res.status === 404 ? PEOPLE_MESSAGES.not_found : 'This could not be saved. Try again.');
			// A clash of the number (or the email) is said at the number, never as a company problem
			// (review 9.2); the server names nobody on purpose.
			const clash = code === 'with_sales_team' || code === 'duplicate';
			const at: FieldKey | null = clash ? (phones.some((p) => p.trim()) ? 'phone' : email.trim() ? 'email' : null) : fieldOf(code);
			if (code === 'duplicate' && data.id && (at === 'phone' || at === 'email')) existing = { id: data.id, at };
			if (at === 'location' || at === 'source') more = true;
			if (at) errors = { [at]: message };
			else error = message;
		} catch {
			error = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

{#snippet openExisting(at: 'phone' | 'email')}
	{#if existing && existing.at === at}
		<a class="open-existing" href="/sales/people/{existing.id}" data-testid="open-existing">Open this lead</a>
	{/if}
{/snippet}

<Dialog
	bind:open
	title={companyName ? `Add a lead at ${companyName}` : 'Add a lead'}
	description={addLeadDescription(powers)}
	dismissible={!busy}
	dirty={typed}
	class="add-lead"
>
	<form class="ui-form" onsubmit={save} aria-busy={busy} novalidate data-testid="add-lead">
		<Field label="Name" width="full" error={errors.name}>
			{#snippet children(a)}<input class="input" bind:value={name} autocomplete="off" {...a.input} data-testid="new-name" />{/snippet}
		</Field>
		{#if !companyId}
			<div class="company">
				<Field label="Company" width="full" optional error={errors.company}>
					{#snippet children(a)}
						<CompanyPicker
							bind:value={company}
							bind:picked={pickedCompany}
							bind:createNew={createCompany}
							bind:matches={companyMatches}
							{...a.input}
							data-testid="new-company"
						/>
					{/snippet}
				</Field>
				{#if near}
					<div class="near" role="group" aria-label="A company with a near name" data-testid="company-near">
						<p>Looks like <strong>{near.name}</strong>. Use that?</p>
						<div class="near-acts">
							<button type="button" class="btn quiet small" onclick={useNear} data-testid="company-use-near">Use {near.name}</button>
							<button type="button" class="btn text small" onclick={keepNew} data-testid="company-keep-new">Keep as a new company</button>
						</div>
					</div>
				{/if}
				{#if newCompany}
					<div class="newco" data-testid="new-company-facts">
						<Field label="Website" width="full" optional error={errors.website}>
							{#snippet children(a)}<input class="input" bind:value={website} autocomplete="off" placeholder="nordhome.com" {...a.input} data-testid="new-company-website" />{/snippet}
						</Field>
						<Field label="Where it is" width="full" optional error={errors.companyLocation}>
							{#snippet children(a)}<input class="input" bind:value={companyLocation} autocomplete="off" placeholder="City, country" {...a.input} data-testid="new-company-location" />{/snippet}
						</Field>
					</div>
				{/if}
			</div>
		{/if}
		<Field label="Job title" width="full" optional>
			{#snippet children(a)}<input class="input" bind:value={jobTitle} autocomplete="off" {...a.input} />{/snippet}
		</Field>
		<div class="numbers">
			<Field label="Phone number" width="full" optional error={errors.phone} hint="With the country code for a number outside India, like +44 7911 123456.">
				{#snippet children(a)}<input class="input" type="tel" bind:value={phones[0]} autocomplete="off" {...a.input} data-testid="new-phone" />{/snippet}
			</Field>
			{@render openExisting('phone')}
			{#each phones.slice(1) as _, j (j)}
				<div class="another">
					<Field label="Another number" width="full">
						{#snippet children(a)}<input class="input" type="tel" bind:value={phones[j + 1]} autocomplete="off" {...a.input} data-testid="new-phone-more" />{/snippet}
					</Field>
					<button type="button" class="btn text small" onclick={() => removeNumber(j + 1)} aria-label="Remove this number">Remove</button>
				</div>
			{/each}
			{#if phones.length < MAX_NUMBERS}
				<div><button type="button" class="btn text small" onclick={addNumber} data-testid="add-another-number">Add another number</button></div>
			{/if}
		</div>
		<div>
			<Field label="Email" width="full" optional error={errors.email}>
				{#snippet children(a)}<input class="input" type="email" bind:value={email} autocomplete="off" placeholder="name@company.com" {...a.input} data-testid="new-email" />{/snippet}
			</Field>
			{@render openExisting('email')}
		</div>
		<Field label="LinkedIn" width="full" optional error={errors.linkedin}>
			{#snippet children(a)}<input class="input" type="url" bind:value={linkedin} autocomplete="off" placeholder="linkedin.com/in/…" {...a.input} data-testid="new-linkedin" />{/snippet}
		</Field>
		{#if apolloShown}
			<label class="check apollo" data-testid="new-apollo">
				<input type="checkbox" bind:checked={findWithApollo} disabled={!linkedin.trim()} />
				<span>
					{apolloLabel(wants)}
					<small>{linkedin.trim() ? cost : 'Paste their LinkedIn first: Apollo finds them by it.'}</small>
				</span>
			</label>
		{/if}
		{#if powers.assign}
			<Field label="Rep">
				{#snippet children(a)}<Select bind:value={rep} options={repOptions(reps)} testid="new-rep" {...a.kit} />{/snippet}
			</Field>
		{/if}
		<NextActionGroup
			bind:day={nextOn}
			bind:time={nextTime}
			bind:action={nextAction}
			bind:waitingFor={nextWaiting}
			options={waitingOptions}
			{today}
			legend="Next action"
			optional
			always={false}
			hint="With no next action they join New leads in Today."
		/>
		<Field label="Note" width="full" optional error={errors.note} hint="The first note on the lead.">
			{#snippet children(a)}<textarea class="input" rows="3" bind:value={note} placeholder="What you know: how you met, what they need." {...a.input} data-testid="new-note"></textarea>{/snippet}
		</Field>
		<details bind:open={more} class="more">
			<summary>More details</summary>
			<div class="more-fields">
				<Field label="Their location" width="full" optional error={errors.location} hint="Sets their country and local time.">
					{#snippet children(a)}<input class="input" bind:value={location} autocomplete="off" placeholder="City, country" {...a.input} data-testid="new-location" />{/snippet}
				</Field>
				<Field label="Source" width="full" optional error={errors.source}>
					{#snippet children(a)}<SuggestInput bind:value={source} options={sources} autocomplete="off" placeholder={ADDED_BY_HAND} {...a.input} data-testid="new-source" />{/snippet}
				</Field>
				{#if powers.assign && lists.length}
					<Field label="List" optional hint="Fresh leads are shared out list by list, in the lists' order.">
						{#snippet children(a)}<Select bind:value={list} options={listOptions} placeholder="No list" testid="new-list" {...a.kit} />{/snippet}
					</Field>
				{/if}
			</div>
		</details>
		<FormMessage message={error} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => void cancel()}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={busy ? 'true' : undefined} data-testid="new-save">{busy ? 'Adding…' : anyway ? 'Add anyway' : 'Add lead'}</button>
		</div>
	</form>
</Dialog>

<style>
	/* The form's own gap stands between fields (no Field margin on top of it). */
	.ui-form > :global(.fld + .fld) {
		margin-top: 0;
	}
	/* The new company's facts: a small inset under Company. */
	.company,
	.numbers {
		display: grid;
		gap: var(--space-2);
	}
	.newco {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-3);
		border-left: 2px solid var(--border);
		margin-left: var(--space-1);
	}
	.newco > :global(.fld + .fld) {
		margin-top: 0;
	}
	.near {
		display: grid;
		gap: var(--space-1);
	}
	.near p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.near strong {
		color: var(--text-strong);
	}
	.near-acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.another {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: end;
		gap: var(--space-2);
	}
	.open-existing {
		font: var(--t-label);
		font-weight: 400;
	}
	/* The Apollo tick: the words may wrap (the cost under them). */
	.apollo {
		align-items: flex-start;
		white-space: normal;
	}
	.apollo > input {
		margin-top: 2px;
	}
	.apollo small {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.more > summary {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.more-fields {
		display: grid;
		gap: var(--space-4);
		margin-top: var(--space-2);
	}
	.more-fields > :global(.fld + .fld) {
		margin-top: 0;
	}
</style>
