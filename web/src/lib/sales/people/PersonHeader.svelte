<script lang="ts">
	/**
	 * The person's details under the page title (design §7.2): the numbers (each with its menu,
	 * where a number is also made main, corrected or removed), "Add a number", the email, and the
	 * fields that are edited in place, the time zone among them (design §6.1). Owner: lane A.
	 */
	import { untrack } from 'svelte';
	import { postJson, sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { askToClose } from '$lib/ui/unsaved.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { countryOptions } from './local-time';
	import { numberWaitLine } from '$lib/sales/imports/apollo-fetch';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { personPatcher } from './api';
	import { PEOPLE_MESSAGES, PHONE_MESSAGES } from './messages';
	import { HIDDEN_WHY, hiddenLine, numberEditItems, removeBody, zoneOptions } from './numbers';
	import Popover from '$lib/ui/Popover.svelte';
	import { groupNumber } from './brief';
	import { fieldChanges, fieldsDirty } from './person-fields';
	import PhoneMenu from './PhoneMenu.svelte';
	import CompanyPicker from './CompanyPicker.svelte';
	import type { PersonDetail } from './types';

	let { person, part = 'all', companyOpen = false, onclose, dirty = $bindable(false) }: {
		person: PersonDetail;
		/** `contact`: the numbers and the email in a row; `main`: the lead page's header (16 Dec):
		 *  the main number large with its menu, "+1 more number" for the others; `fields`: the
		 *  details to edit (the Edit dialog); `all`: the row and the fields. */
		part?: 'all' | 'contact' | 'fields' | 'main';
		/** The Company field opens ready to pick (the brief's "No company yet · Add one"). */
		companyOpen?: boolean;
		/** `fields` in the Edit dialog: Cancel, and after a save. */
		onclose?: () => void;
		/** `fields`: typed details or a contact switch not saved yet (the dialog asks before it
		 *  closes; round 2, 24 Dec). Bind it: `bind:dirty`. */
		dirty?: boolean;
	} = $props();

	// The lead's company (17 Dec: the lead page had no way to set or change it): picked from the
	// matches or made new, as on Add lead; "No company" takes it away. Saved on Save.
	// svelte-ignore state_referenced_locally
	let changingCompany = $state(companyOpen);
	let coTyped = $state('');
	let coPicked = $state<{ id: string; name: string } | null>(null);
	let coNew = $state(false);
	let coMatches = $state(false);
	let coError = $state('');
	function startCompany() {
		coTyped = '';
		coPicked = null;
		coNew = false;
		coError = '';
		changingCompany = true;
	}
	async function saveCompany(event: SubmitEvent) {
		event.preventDefault();
		const typed = coTyped.trim();
		if (!typed) {
			coError = 'Type the company’s name, then pick it or create it.';
			return;
		}
		if (!coPicked && !coNew && coMatches) {
			coError = `Pick a company from the list, or choose Create new company “${typed}”.`;
			return;
		}
		if (coPicked && coPicked.id === person.company_id) {
			changingCompany = false;
			return;
		}
		await setCompany(coPicked ? { company_id: coPicked.id } : { company_name: typed });
	}
	async function setCompany(fields: Record<string, unknown>) {
		coError = '';
		const r = await mutator.run(() => patcher.patch(fields), {
			done: fields.company_id === null ? 'Company taken away' : 'Company changed',
			messages: PEOPLE_MESSAGES
		});
		if (r.status === 'ok') changingCompany = false;
		else coError = messageOf(r);
	}
	const main = $derived(person.phones.find((p) => p.is_main) ?? person.phones[0]);
	const others = $derived(person.phones.filter((p) => p.id !== main?.id));
	let othersOpen = $state(false);
	const countries = $derived(countryOptions(person.country));
	const patcher = $derived(personPatcher(person.id, () => person.updated_at));
	const ref = $derived({
		id: person.id,
		name: person.name,
		company_name: person.company_name,
		do_not_contact: person.do_not_contact,
		whatsapp_opt_out: person.whatsapp_opt_out,
		zone: person.zone,
		calls_from: person.calls_from
	});

	const zones = $derived(zoneOptions(person.time_zone));

	// The Edit dialog's details (UI audit, 23 Dec): plain fields saved together by Save, never text
	// that turns into a field (and on a phone into a second sheet over the first).
	const startDraft = () => ({
		name: person.name ?? '',
		job_title: person.job_title ?? '',
		email: person.email ?? '',
		linkedin_url: person.linkedin_url ?? '',
		location: person.location ?? '',
		time_zone: person.time_zone ?? '',
		country: person.country ?? '',
		do_not_contact: !!person.do_not_contact,
		whatsapp_opt_out: !!person.whatsapp_opt_out,
		email_opt_out: !!person.email_opt_out
	});
	let draft = $state(untrack(startDraft));
	let saved = $state.raw(untrack(startDraft));
	$effect(() => {
		dirty = fieldsDirty(draft, saved);
	});
	/** Cancel asks "Close without saving?" first when something typed would be lost. */
	async function cancelFields() {
		if (fieldsDirty(draft, saved) && !(await askToClose())) return;
		onclose?.();
	}
	let nameError = $state('');
	let fieldsMessage = $state('');
	const formId = $derived(`person-fields-${person.id}`);
	async function saveFields(event?: SubmitEvent) {
		event?.preventDefault();
		if (mutator.busy) return;
		nameError = draft.name.trim() ? '' : 'Type a name.';
		if (nameError) return;
		const changes = fieldChanges($state.snapshot(draft), saved);
		if (Object.keys(changes).length === 0) {
			onclose?.();
			return;
		}
		const r = await mutator.run(() => patcher.patch(changes), { done: 'Details saved', messages: PEOPLE_MESSAGES });
		fieldsMessage = messageOf(r);
		if (r.status === 'ok') {
			saved = $state.snapshot(draft);
			onclose?.();
		}
	}

	// The numbers: add, correct, remove, make main (design §6.1: "one marked main").
	const mutator = useMutator();
	const phonesUrl = $derived(`/api/sales/people/${person.id}/phones`);
	let adding = $state(false);
	let addRaw = $state('');
	let addMain = $state(false);
	let correcting = $state<string | null>(null);
	let correctOpen = $state(false);
	let correctRaw = $state('');
	let message = $state('');

	/** "Add a number" in the page's "…" menu opens the same window. */
	export function startAdd() {
		addRaw = '';
		addMain = person.phones.length === 0;
		message = '';
		adding = true;
	}
	async function add(event: SubmitEvent) {
		event.preventDefault();
		if (!addRaw.trim()) {
			message = PEOPLE_MESSAGES.invalid_phone;
			return;
		}
		const r = await mutator.run(() => postJson(fetch, phonesUrl, { raw: addRaw.trim(), is_main: addMain }), {
			done: 'Number added',
			messages: PHONE_MESSAGES,
			onOk: () => {
				adding = false;
				patcher.reset();
			}
		});
		message = messageOf(r);
	}
	function startCorrect(id: string) {
		// A dialog opened from the "Other numbers" popover must not sit under it (small-laptop check, 29 Dec).
		othersOpen = false;
		correcting = id;
		correctRaw = person.phones.find((p) => p.id === id)?.e164 ?? '';
		message = '';
		correctOpen = true;
	}
	async function correct(event: SubmitEvent) {
		event.preventDefault();
		if (!correcting) return;
		if (!correctRaw.trim()) {
			message = PEOPLE_MESSAGES.invalid_phone;
			return;
		}
		const id = correcting;
		const r = await mutator.run(() => sendJson(fetch, 'PATCH', `${phonesUrl}/${id}`, { raw: correctRaw.trim() }), {
			done: 'Number corrected',
			messages: PHONE_MESSAGES,
			onOk: () => {
				correctOpen = false;
				patcher.reset();
			}
		});
		message = messageOf(r);
	}
	async function makeMain(id: string) {
		await mutator.run(() => sendJson(fetch, 'PATCH', `${phonesUrl}/${id}`, { is_main: true }), {
			done: 'Main number changed',
			messages: PHONE_MESSAGES,
			onOk: () => patcher.reset()
		});
	}
	async function remove(id: string) {
		othersOpen = false;
		const ph = person.phones.find((p) => p.id === id);
		const ask = {
			title: `Remove ${ph?.e164 ?? 'this number'}?`,
			body: removeBody(id, person.phones, {
				lane: person.lane,
				status: person.status,
				unknownCaller: person.unknown_caller,
				apolloNumber: person.apollo_number
			}),
			confirmLabel: 'Remove',
			cancelLabel: 'Keep it',
			danger: true
		};
		if (!(await confirmAction(ask))) return;
		await mutator.run(() => sendJson(fetch, 'DELETE', `${phonesUrl}/${id}`), {
			done: 'Number removed',
			messages: PHONE_MESSAGES,
			onOk: () => patcher.reset()
		});
	}
	const edits = { makeMain: (id: string) => void makeMain(id), correct: startCorrect, remove: (id: string) => void remove(id) };
</script>

<div class="head" class:contact={part === 'contact'} class:main-only={part === 'main'} data-testid={part === 'contact' || part === 'main' ? 'person-contact' : 'person-header'}>
	{#if part === 'main'}
		<div class="num1" role="group" aria-label="Numbers">
			{#if main}
				{@const phone = { id: main.id, e164: main.e164, is_main: main.is_main, valid: main.valid }}
				<PhoneMenu
					person={ref}
					{phone}
					big
					display={groupNumber(main.e164)}
					more={[...numberEditItems(phone, edits), { label: 'Add a number…', onselect: startAdd }]}
				/>
			{:else}
				<span class="none">{person.hidden_phones ? 'No mobile number' : 'No number yet'}</span>
				<button type="button" class="btn quiet small" onclick={startAdd} data-testid="add-number">Add a number</button>
			{/if}
			{#if others.length}
				<Popover bind:open={othersOpen} label="Other numbers" align="end" titled>
					{#snippet trigger({ props })}
						<button {...props} type="button" class="others" data-testid="other-numbers">+{others.length} more {others.length === 1 ? 'number' : 'numbers'}</button>
					{/snippet}
					<div class="list">
						{#each others as ph (ph.id)}
							{@const phone = { id: ph.id, e164: ph.e164, is_main: ph.is_main, valid: ph.valid }}
							<PhoneMenu person={ref} {phone} display={groupNumber(ph.e164)} more={numberEditItems(phone, edits)} />
						{/each}
						<button type="button" class="btn quiet small" onclick={() => { othersOpen = false; startAdd(); }} data-testid="add-number">Add a number</button>
					</div>
				</Popover>
			{/if}
			{#if hiddenLine(person.hidden_phones)}
				<span class="hidden-note" title={HIDDEN_WHY} data-testid="hidden-numbers">{hiddenLine(person.hidden_phones)}<span class="sr-only">. {HIDDEN_WHY}</span></span>
			{/if}
		</div>
		{#if numberWaitLine(person.apollo_number)}
			<p class="apollo" role="status" data-testid="apollo-number" data-state={person.apollo_number}>{numberWaitLine(person.apollo_number)}</p>
		{/if}
	{/if}
	{#if part === 'all' || part === 'contact'}
	<div class="numbers" role="group" aria-label="Numbers">
		{#each person.phones as ph (ph.id)}
			{@const phone = { id: ph.id, e164: ph.e164, is_main: ph.is_main, valid: ph.valid }}
			<PhoneMenu person={ref} {phone} more={numberEditItems(phone, edits)} />
		{:else}
			<span class="none">{person.hidden_phones ? 'No mobile number' : 'No number yet'}</span>
		{/each}
		<button type="button" class="btn quiet small" onclick={startAdd} data-testid="add-number">Add a number</button>
		{#if person.email}
			<a class="mail" href="mailto:{person.email}">{person.email}</a>
		{/if}
	</div>

	{#if hiddenLine(person.hidden_phones)}
		<p class="apollo" title={HIDDEN_WHY} data-testid="hidden-numbers">{hiddenLine(person.hidden_phones)}<span class="sr-only">. {HIDDEN_WHY}</span></p>
	{/if}
	{#if numberWaitLine(person.apollo_number)}
		<p class="apollo" role="status" data-testid="apollo-number" data-state={person.apollo_number}>{numberWaitLine(person.apollo_number)}</p>
	{/if}
	{/if}
	{#if part === 'all' || part === 'fields'}
	<form id={formId} class="draft" onsubmit={saveFields} novalidate></form>
	<div class="fields">
		<div>
			<Field label="Name" error={nameError} width="full">
				{#snippet children(a)}<input class="input" form={formId} autocomplete="off" maxlength="200" bind:value={draft.name} {...a.input} data-testid="edit-name" />{/snippet}
			</Field>
		</div>
		<div>
			<Field label="Job title" optional width="full">
				{#snippet children(a)}<input class="input" form={formId} autocomplete="off" maxlength="200" bind:value={draft.job_title} {...a.input} data-testid="edit-job-title" />{/snippet}
			</Field>
		</div>
		<div class="company" data-testid="edit-company-row">
			<span class="co-label" id="company-dt-{person.id}">Company</span>
			<div class="co-value">
				{#if !changingCompany}
					<span class:none={!person.company_name}>{person.company_name ?? 'No company yet'}</span>
					<button type="button" class="btn text small" onclick={startCompany} data-testid="edit-company">{person.company_name ? 'Change' : 'Add one'}</button>
				{:else}
					<form class="co-form" onsubmit={saveCompany} novalidate>
						<CompanyPicker
							bind:value={coTyped}
							bind:picked={coPicked}
							bind:createNew={coNew}
							bind:matches={coMatches}
							aria-label="Company"
							aria-invalid={coError ? 'true' : undefined}
							data-testid="edit-company-input"
						/>
						{#if coError}<p class="co-err" role="alert">{coError}</p>{/if}
						<div class="co-acts">
							{#if person.company_id}
								<button type="button" class="btn text small" onclick={() => void setCompany({ company_id: null })} data-testid="edit-company-none">No company</button>
							{/if}
							<button type="button" class="btn quiet small" onclick={() => (changingCompany = false)}>Cancel</button>
							<button type="submit" class="btn quiet small" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="edit-company-save">Save company</button>
						</div>
					</form>
				{/if}
			</div>
		</div>
		<div>
			<Field label="Email" optional width="full">
				{#snippet children(a)}<input class="input" form={formId} type="email" autocomplete="off" maxlength="320" bind:value={draft.email} {...a.input} data-testid="edit-email" />{/snippet}
			</Field>
		</div>
		<div>
			<Field label="LinkedIn link" optional width="full">
				{#snippet children(a)}<input class="input" form={formId} type="url" autocomplete="off" bind:value={draft.linkedin_url} {...a.input} data-testid="edit-linkedin" />{/snippet}
			</Field>
		</div>
		<div>
			<Field label="Location" optional width="full">
				{#snippet children(a)}<input class="input" form={formId} autocomplete="off" maxlength="200" bind:value={draft.location} {...a.input} data-testid="edit-location" />{/snippet}
			</Field>
		</div>
		<div>
			<!-- Chosen from the list (typing the first letters jumps there). -->
			<Field label="Time zone" width="full">
				{#snippet children(a)}<Select bind:value={draft.time_zone} options={zones} placeholder="Add a time zone" testid="edit-time-zone" {...a.kit} />{/snippet}
			</Field>
		</div>
		<div>
			<!-- By its name only ("India"), chosen from the list (typing jumps there). -->
			<Field label="Country" width="full">
				{#snippet children(a)}<Select bind:value={draft.country} options={countries} placeholder="Add a country" testid="edit-country" {...a.kit} />{/snippet}
			</Field>
		</div>
	</div>

	<fieldset class="checks optouts" data-testid="optouts">
		<legend>Contact</legend>
		<label class="check"><input type="checkbox" role="switch" class="switch" form={formId} bind:checked={draft.do_not_contact} data-testid="opt-dnc" /> Do not contact</label>
		{#if draft.do_not_contact}<p class="dnc-note" data-testid="dnc-note">This lead will not appear in Today.</p>{/if}
		<label class="check"><input type="checkbox" role="switch" class="switch" form={formId} bind:checked={draft.whatsapp_opt_out} /> No WhatsApp</label>
		<label class="check"><input type="checkbox" role="switch" class="switch" form={formId} bind:checked={draft.email_opt_out} /> No email</label>
		{#if part === 'fields'}<p class="dnc-note" data-testid="optouts-apply">Press Save details to apply.</p>{/if}
	</fieldset>
	{#if part === 'fields'}
		<FormMessage message={fieldsMessage} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => void cancelFields()} data-testid="edit-cancel">Cancel</button>
			<button type="submit" form={formId} class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="edit-save">Save details</button>
		</div>
	{/if}
	{/if}
</div>

<Dialog bind:open={adding} title="Add a number" dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={add} novalidate>
		<Field label="Number" hint="With the country code for a number outside India, like +44 7911 123456.">
			{#snippet children(a)}<input class="input" type="tel" autocomplete="off" bind:value={addRaw} {...a.input} data-testid="add-number-raw" />{/snippet}
		</Field>
		<label class="check"><input type="checkbox" bind:checked={addMain} data-testid="add-number-main" /> Make it the main number</label>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (adding = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="add-number-save">Add number</button>
		</div>
	</form>
</Dialog>

<Dialog bind:open={correctOpen} title="Correct the number" dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={correct} novalidate>
		<Field label="Number">
			{#snippet children(a)}<input class="input" type="tel" autocomplete="off" bind:value={correctRaw} {...a.input} data-testid="correct-number-raw" />{/snippet}
		</Field>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (correctOpen = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="correct-number-save">Save number</button>
		</div>
	</form>
</Dialog>

<style>
	.dnc-note {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.head {
		display: grid;
		gap: var(--space-4);
		margin-bottom: var(--space-6);
		min-width: 0;
	}
	.head.contact {
		gap: var(--space-2);
		margin-bottom: var(--space-4);
	}
	.head.main-only {
		gap: 0;
		margin: 0;
		justify-items: end;
	}
	.num1 {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
	}
	.others {
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-2);
		font: var(--t-tiny);
		cursor: pointer;
	}
	.others:hover {
		color: var(--text-strong);
		text-decoration: underline;
	}
	.list {
		display: grid;
		gap: var(--space-1);
		justify-items: start;
	}
	.main-only .apollo {
		font: var(--t-tiny);
	}
	/* Short and on one line, so it never squeezes the name beside it (UI review, 23 Dec). */
	.hidden-note {
		color: var(--text-2);
		font: var(--t-tiny);
		white-space: nowrap;
	}
	@media (max-width: 767px) {
		.head.main-only {
			justify-items: start;
		}
		.num1 {
			flex-direction: row;
			flex-wrap: wrap;
			align-items: baseline;
			gap: var(--space-2);
		}
	}
	.numbers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
		align-items: center;
	}
	.mail {
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.none {
		color: var(--text-2);
	}
	.apollo {
		margin: 0;
		color: var(--text-2);
	}
	.draft {
		display: none;
	}
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
		gap: var(--space-4) var(--space-5);
		margin: 0;
	}
	.fields > div {
		min-width: 0;
	}
	.company {
		display: grid;
		gap: var(--space-1);
		align-content: start;
	}
	.co-label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.co-value {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		min-height: var(--hit);
		gap: var(--space-1) var(--space-2);
		overflow-wrap: anywhere;
	}
	.co-form {
		display: grid;
		gap: var(--space-2);
		width: 100%;
	}
	.co-err {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--danger);
	}
	.co-acts {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	.optouts legend {
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
