<script lang="ts">
	/**
	 * Add a person: name, company (typed, or the one given), job title, email and a number. A
	 * person you already have is named with a link; one that is another rep's gets the plain
	 * "already with the sales team" sentence and nothing else. Owner: lane A.
	 */
	import { askToClose } from '$lib/ui/unsaved.svelte';
	import { sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import { repZone } from '../rep-zone';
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

	let name = $state('');
	let company = $state('');
	let jobTitle = $state('');
	let email = $state('');
	let phone = $state('');
	let error = $state('');
	let existing = $state<string | null>(null);
	let busy = $state(false);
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

	function reset() {
		name = company = jobTitle = email = phone = error = nextOn = nextWaiting = '';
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

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		error = '';
		existing = null;
		if (!name.trim()) {
			error = PEOPLE_MESSAGES.invalid_name;
			return;
		}
		busy = true;
		try {
			const body: Record<string, unknown> = { name: name.trim() };
			if (companyId) body.company_id = companyId;
			else if (company.trim()) body.company_name = company.trim();
			if (jobTitle.trim()) body.job_title = jobTitle.trim();
			if (email.trim()) body.email = email.trim();
			if (phone.trim()) body.phones = [{ raw: phone.trim(), is_main: true }];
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
			error = PEOPLE_MESSAGES[code] ?? (res.status === 404 ? PEOPLE_MESSAGES.not_found : 'This could not be saved. Try again.');
		} catch {
			error = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title={companyName ? `Add someone at ${companyName}` : 'Add a person'} dismissible={!busy} dirty={typed}>
	<form class="form" onsubmit={save}>
		<label>Name<input class="input" bind:value={name} autocomplete="off" data-testid="new-name" /></label>
		{#if !companyId}
			<label>Company<input class="input" bind:value={company} autocomplete="off" data-testid="new-company" /></label>
		{/if}
		<label>Job title<input class="input" bind:value={jobTitle} autocomplete="off" /></label>
		<label>Email<input class="input" type="email" bind:value={email} autocomplete="off" /></label>
		<label>Phone number<input class="input" type="tel" bind:value={phone} autocomplete="off" placeholder="98765 01234 or +44 7911 123456" data-testid="new-phone" /></label>
		<fieldset class="next">
			<legend>Next action (optional)</legend>
			<DatePicker bind:value={nextOn} label="Next action day" min={today} {today} placeholder="Pick a date" />
			{#if nextOn}<NextActionFields bind:action={nextAction} bind:waitingFor={nextWaiting} options={waitingOptions} />{/if}
		</fieldset>
		{#if error}<FormMessage message={error} />{/if}
		{#if existing}<p><a href="/sales/people/{existing}" data-testid="open-existing">Open this person</a></p>{/if}
		<div class="actions">
			<button type="button" class="btn quiet" onclick={() => void cancel()}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={busy} data-testid="new-save">Add person</button>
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
	.next legend {
		font: var(--t-label);
		color: var(--text-2);
		margin-bottom: var(--space-1);
	}
	.form {
		display: grid;
		gap: var(--space-3);
	}
	label {
		display: grid;
		gap: var(--space-1);
		font: var(--t-label);
		color: var(--text-strong);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
