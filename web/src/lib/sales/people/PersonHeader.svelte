<script lang="ts">
	/**
	 * The person's details under the page title (design §7.2): the numbers (each with its menu,
	 * where a number is also made main, corrected or removed), "Add a number", the email, and the
	 * fields that are edited in place, the time zone among them (design §6.1). Owner: lane A.
	 */
	import { postJson, sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { countryOptions } from './local-time';
	import { numberWaitLine } from '$lib/sales/imports/apollo-fetch';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { personPatcher } from './api';
	import { PEOPLE_MESSAGES, PHONE_MESSAGES } from './messages';
	import { numberEditItems, zoneOptions } from './numbers';
	import PhoneMenu from './PhoneMenu.svelte';
	import type { PersonDetail } from './types';

	let { person, part = 'all' }: {
		person: PersonDetail;
		/** `contact`: the numbers and the email, drawn above the History (review 8.3); `fields`: the
		 *  rest, in the Details tab; `all`: both. */
		part?: 'all' | 'contact' | 'fields';
	} = $props();
	const countries = $derived(countryOptions(person.country));
	let countryDraw = $state(0);
	async function setCountry(code: string) {
		if (!code || code === person.country) return;
		const r = await mutator.run(() => patcher.patch({ country: code }), {
			done: 'Country changed',
			messages: PEOPLE_MESSAGES
		});
		if (r.status !== 'ok') countryDraw++;
	}

	const patcher = $derived(personPatcher(person.id, () => person.updated_at));
	const ref = $derived({
		id: person.id,
		name: person.name,
		company_name: person.company_name,
		do_not_contact: person.do_not_contact,
		whatsapp_opt_out: person.whatsapp_opt_out
	});

	const field = (name: string) => (value: string) => patcher.patch({ [name]: value });
	const zones = $derived(zoneOptions(person.time_zone));
	// The time zone is chosen from the list (typing the first letters jumps there); saved on a
	// choice. A refused change shows the zone held again.
	let zoneDraw = $state(0);
	async function setZone(tz: string) {
		if (!tz || tz === person.time_zone) return;
		const r = await mutator.run(() => patcher.patch({ time_zone: tz }), {
			done: `Time zone set to ${tz}`,
			messages: PEOPLE_MESSAGES
		});
		if (r.status !== 'ok') zoneDraw++;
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
		const ph = person.phones.find((p) => p.id === id);
		const ask = {
			title: `Remove ${ph?.e164 ?? 'this number'}?`,
			body: ph?.is_main && person.phones.length > 1 ? 'Another number becomes the main one.' : 'Calls already made keep it.',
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

<div class="head" class:contact={part === 'contact'} data-testid={part === 'contact' ? 'person-contact' : 'person-header'}>
	{#if part !== 'fields'}
	<div class="numbers" role="group" aria-label="Numbers">
		{#each person.phones as ph (ph.id)}
			{@const phone = { id: ph.id, e164: ph.e164, is_main: ph.is_main, valid: ph.valid }}
			<PhoneMenu person={ref} {phone} more={numberEditItems(phone, edits)} />
		{:else}
			<span class="none">No number yet</span>
		{/each}
		<button type="button" class="btn quiet small" onclick={startAdd} data-testid="add-number">Add a number</button>
		{#if person.email}
			<a class="mail" href="mailto:{person.email}">{person.email}</a>
		{/if}
	</div>

	{#if numberWaitLine(person.apollo_number)}
		<p class="apollo" role="status" data-testid="apollo-number" data-state={person.apollo_number}>{numberWaitLine(person.apollo_number)}</p>
	{/if}
	{/if}
	{#if part !== 'contact'}
	<dl class="fields">
		<div>
			<dt>Name</dt>
			<dd><InlineEdit as="text" label="Name" value={person.name} save={field('name')} messages={PEOPLE_MESSAGES} testid="edit-name" /></dd>
		</div>
		<div>
			<dt>Job title</dt>
			<dd>
				<InlineEdit as="text" label="Job title" value={person.job_title ?? ''} required={false} placeholder="Add a job title" save={field('job_title')} messages={PEOPLE_MESSAGES} testid="edit-job-title" />
			</dd>
		</div>
		<div>
			<dt>Email</dt>
			<dd>
				<InlineEdit as="text" label="Email" value={person.email ?? ''} required={false} placeholder="Add an email" save={field('email')} messages={PEOPLE_MESSAGES} testid="edit-email" />
			</dd>
		</div>
		<div>
			<dt>LinkedIn</dt>
			<dd>
				<InlineEdit as="text" label="LinkedIn link" value={person.linkedin_url ?? ''} required={false} placeholder="Add a link" save={field('linkedin_url')} messages={PEOPLE_MESSAGES} />
			</dd>
		</div>
		<div>
			<dt>Location</dt>
			<dd>
				<InlineEdit as="text" label="Location" value={person.location ?? ''} required={false} placeholder="Add a location" save={field('location')} messages={PEOPLE_MESSAGES} />
			</dd>
		</div>
		<div>
			<dt>Time zone</dt>
			<dd>
				{#key zoneDraw}
					<Select label="Time zone" value={person.time_zone ?? ''} options={zones} placeholder="Add a time zone" onValueChange={setZone} testid="edit-time-zone" />
				{/key}
			</dd>
		</div>
		<div>
			<dt>Country</dt>
			<dd>
				<!-- By its name only ("India"), chosen from the list (typing jumps there). -->
				{#key countryDraw}
					<Select label="Country" value={person.country ?? ''} options={countries} placeholder="Add a country" onValueChange={setCountry} testid="edit-country" />
				{/key}
			</dd>
		</div>
	</dl>

	<fieldset class="checks optouts" data-testid="optouts">
		<legend>Contact</legend>
		<label class="check"
			><input
				type="checkbox"
				role="switch"
				class="switch"
				checked={person.do_not_contact}
				onchange={(e) => void patcher.patch({ do_not_contact: e.currentTarget.checked })}
				data-testid="opt-dnc"
			/> Do not contact</label
		>
		{#if person.do_not_contact}<p class="dnc-note" data-testid="dnc-note">This lead will not appear in Today.</p>{/if}
		<label class="check"
			><input
				type="checkbox"
				role="switch"
				class="switch"
				checked={person.whatsapp_opt_out}
				onchange={(e) => void patcher.patch({ whatsapp_opt_out: e.currentTarget.checked })}
			/> No WhatsApp</label
		>
		<label class="check"
			><input
				type="checkbox"
				role="switch"
				class="switch"
				checked={person.email_opt_out}
				onchange={(e) => void patcher.patch({ email_opt_out: e.currentTarget.checked })}
			/> No email</label
		>
	</fieldset>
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
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
		gap: var(--space-3) var(--space-6);
		margin: 0;
	}
	.fields > div {
		min-width: 0;
	}
	dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.optouts legend {
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
