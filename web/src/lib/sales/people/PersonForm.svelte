<script lang="ts">
	/**
	 * Add a person: name, company (picked from the matches, or an explicit new one), job title,
	 * email and a number. A person you already have is named with a link; one that is another rep's
	 * gets the plain "already with the sales team" sentence and nothing else. Owner: lane A.
	 *
	 * Each error stands under its own field, linked to it (review 9.4, sign-in's pattern). A number
	 * that is not a valid phone number is asked about first: "Check it, or add anyway" (the lead
	 * page would grey Call and WhatsApp for it). While it saves the button says "Adding…" and the
	 * form is marked busy (review 6.5).
	 */
	import { askToClose } from '$lib/ui/unsaved.svelte';
	import { sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import { repZone } from '../rep-zone';
	import CompanyPicker from './CompanyPicker.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import NextActionFields from './NextActionFields.svelte';
	import type { NextAction } from './next-action';
	import { loadStatuses } from './statuses';

	let { open = $bindable(false), companyId, companyName, onsaved }: {
		open?: boolean;
		/** Add to this company: it is fixed and not asked for. */
		companyId?: string;
		companyName?: string;
		onsaved: (id: string) => void;
	} = $props();

	type FieldKey = 'name' | 'company' | 'email' | 'phone';

	let name = $state('');
	let company = $state('');
	let pickedCompany = $state<{ id: string; name: string } | null>(null);
	let createCompany = $state(false);
	let companyMatches = $state(false);
	let jobTitle = $state('');
	let email = $state('');
	let phone = $state('');
	let error = $state('');
	let errors = $state<Partial<Record<FieldKey, string>>>({});
	let existing = $state<string | null>(null);
	let busy = $state(false);
	// The number was found not valid once: the next press adds it as typed.
	let phoneAsked = $state('');
	// An optional next action (CRM feedback, 14 Dec: "emailed them, back in two days").
	let nextOn = $state('');
	let nextAction = $state<NextAction>('call');
	let nextWaiting = $state('');
	let waitingOptions = $state<string[]>([]);
	const today = $derived(repZone.today());
	// Lane E hook-up (1.1): typed work asks before Escape, Back, Cancel or a reload throws it away.
	const typed = $derived(!busy && [name, company, jobTitle, email, phone, nextOn, nextWaiting].some((v) => v.trim() !== ''));
	async function cancel() {
		if (!typed || (await askToClose())) open = false;
	}
	const anyway = $derived(phoneAsked !== '' && phoneAsked === phone.trim());

	function reset() {
		name = company = jobTitle = email = phone = error = nextOn = nextWaiting = phoneAsked = '';
		pickedCompany = null;
		createCompany = false;
		errors = {};
		nextAction = 'call';
		existing = null;
	}

	$effect(() => {
		if (!open) return;
		void loadStatuses(fetch)
			.then((s) => (waitingOptions = s.waiting_for ?? []))
			.catch(() => {});
	});

	$effect(() => {
		if (!open) reset();
	});

	/** The field a refusal belongs to. */
	function fieldOf(code: string): FieldKey | null {
		if (code === 'invalid_name') return 'name';
		if (code === 'invalid_company_name' || code === 'one_company') return 'company';
		if (code === 'invalid_email') return 'email';
		if (code === 'invalid_phone' || code === 'phone_not_valid') return 'phone';
		return null;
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
		busy = true;
		try {
			const body: Record<string, unknown> = { name: name.trim() };
			if (companyId) body.company_id = companyId;
			else if (pickedCompany) body.company_id = pickedCompany.id;
			else if (company.trim()) body.company_name = company.trim();
			if (jobTitle.trim()) body.job_title = jobTitle.trim();
			if (email.trim()) body.email = email.trim();
			if (phone.trim()) {
				body.phones = [{ raw: phone.trim(), is_main: true }];
				if (!anyway) body.check_phones = true;
			}
			if (nextOn) body.next_action = { on: nextOn, action: nextAction, ...(nextWaiting.trim() ? { waiting_for: nextWaiting.trim() } : {}) };
			const res = await sendJson(fetch, 'POST', '/api/sales/people', body);
			const data = (await res.json().catch(() => ({}))) as { id?: string; code?: string; error?: string };
			if (res.ok && data.id) {
				open = false;
				onsaved(data.id);
				return;
			}
			const code = data.code ?? data.error ?? '';
			if (code === 'duplicate' && data.id) existing = data.id;
			if (code === 'phone_not_valid') phoneAsked = phone.trim();
			const message = PEOPLE_MESSAGES[code] ?? (res.status === 404 ? PEOPLE_MESSAGES.not_found : 'This could not be saved. Try again.');
			// A clash of the number (or the email) is said at the number, never as a company problem
			// (review 9.2); the server names nobody on purpose.
			const at: FieldKey | null = code === 'with_sales_team' || code === 'duplicate' ? (phone.trim() ? 'phone' : email.trim() ? 'email' : null) : fieldOf(code);
			if (at) errors = { [at]: message };
			else error = message;
		} catch {
			error = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title={companyName ? `Add a lead at ${companyName}` : 'Add a lead'} dismissible={!busy} dirty={typed}>
	<form class="form" onsubmit={save} aria-busy={busy} novalidate>
		<Field label="Name" width="full" error={errors.name}>
			{#snippet children(a)}<input class="input" bind:value={name} autocomplete="off" {...a.input} data-testid="new-name" />{/snippet}
		</Field>
		{#if !companyId}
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
		{/if}
		<Field label="Job title" width="full" optional>
			{#snippet children(a)}<input class="input" bind:value={jobTitle} autocomplete="off" {...a.input} />{/snippet}
		</Field>
		<Field label="Email" width="full" optional error={errors.email}>
			{#snippet children(a)}<input class="input" type="email" bind:value={email} autocomplete="off" {...a.input} />{/snippet}
		</Field>
		<Field label="Phone number" width="full" optional error={errors.phone}>
			{#snippet children(a)}<input class="input" type="tel" bind:value={phone} autocomplete="off" placeholder="98765 01234 or +44 7911 123456" {...a.input} data-testid="new-phone" />{/snippet}
		</Field>
		<fieldset class="next">
			<legend>Next action <span class="opt">(optional)</span></legend>
			<DatePicker bind:value={nextOn} label="Next action day" min={today} {today} placeholder="Pick a date" />
			{#if nextOn}<NextActionFields bind:action={nextAction} bind:waitingFor={nextWaiting} options={waitingOptions} />{/if}
		</fieldset>
		{#if error}<FormMessage message={error} />{/if}
		{#if existing}<p><a href="/sales/people/{existing}" data-testid="open-existing">Open this lead</a></p>{/if}
		<div class="actions">
			<button type="button" class="btn quiet" onclick={() => void cancel()}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={busy} data-testid="new-save">{busy ? 'Adding…' : anyway ? 'Add anyway' : 'Add lead'}</button>
		</div>
	</form>
</Dialog>

<style>
	.next {
		display: grid;
		gap: var(--space-2);
		border: 0;
		padding: 0;
		margin: 0;
	}
	/* As a field's label (review 4.6): no legend inset, "(optional)" in the same light weight. */
	.next legend {
		padding: 0;
		font: var(--t-label);
		color: var(--text-2);
		margin-bottom: var(--space-1);
	}
	.next .opt {
		font-weight: 400;
	}
	.form {
		display: grid;
		gap: var(--space-3);
	}
	/* The fields' own gap is the form's. */
	.form > :global(.fld + .fld) {
		margin-top: 0;
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
