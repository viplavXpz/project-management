<!--
	The one dialog for an agreed date or an agreed milestone (it used to be two forms): ask the client
	in the portal, or write down that they agreed already. An agreed date never moves without one of
	the two.
-->
<script lang="ts" module>
	import type { ChangeKind } from '$lib/project/types';

	export interface NewDate {
		projectId: string;
		milestoneId: string;
		name: string;
		agreed: string;
		kind?: ChangeKind;
		/** Prefilled: the suggestion after a delay, or the date someone just picked. */
		to?: string;
		reason?: string;
		/** The earliest day a recorded agreement may carry. */
		min?: string;
		/** Nobody at the client can sign in to answer: starts on "They already agreed". */
		nobodyCanAnswer?: boolean;
	}
</script>

<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { formatDay, rowDay } from '$lib/format';
	import { loadReach, loadSending, planNotified, type Reach, type Sending } from '$lib/notify/sending';
	import AgreedFields from '$lib/said/AgreedFields.svelte';
	import { decisionEffect } from '$lib/said/said';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { guardedClose } from './guarded-close.svelte';

	let { request, onclose }: { request: NewDate | null; onclose: () => void } = $props();

	const mutator = createMutator();
	let mode = $state<'ask' | 'record'>('ask');
	let to = $state('');
	let reason = $state('');
	let tried = $state(false);
	let message = $state('');
	let agreedTouched = $state(false);
	let agreement = $state<ReturnType<typeof AgreedFields>>();
	let sending = $state<Sending | null>(null);
	let reach = $state<Reach | null>(null);
	let before = $state('');

	const kind = $derived<ChangeKind>(request?.kind ?? 'move');
	const canRecord = $derived.by(() => {
		const me = page.data.me as components['schemas']['MeResponse'] | undefined;
		const own = (me?.project_caps as Record<string, string[]> | undefined)?.[request?.projectId ?? ''] ?? [];
		return [...(me?.studio_caps ?? []), ...own].includes('client_decision.record');
	});
	$effect(() => {
		const r = request;
		if (!r) return;
		untrack(() => {
			mode = r.nobodyCanAnswer && canRecord ? 'record' : 'ask';
			to = r.to ?? '';
			reason = r.reason ?? '';
			before = `${to}|${reason}`;
			tried = false;
			message = '';
			void loadSending().then((s) => (sending = s));
			void loadReach(r.projectId).then((x) => (reach = x));
		});
	});

	const toError = $derived(
		kind !== 'move' ? '' : !to ? 'Choose the new date.' : to === request?.agreed ? 'This is the agreed date already.' : ''
	);
	const reasonError = $derived(reason.trim() ? '' : 'Write the reason the client reads.');
	const title = $derived(
		!request
			? ''
			: kind === 'move'
				? `New date for ${request.name}`
				: kind === 'remove'
					? `Take ${request.name} off the plan?`
					: `Make ${request.name} internal?`
	);
	const MESSAGES: Record<string, string> = {
		dates_out_of_order:
			'That date would put this milestone after a later client milestone (or before an earlier one). Pick a date that keeps them in order.',
		date_locked: 'This date is agreed with the client. Ask them, or record that they agreed.',
		plan_sent: 'The plan is with the client to confirm. You can ask once they confirm it.'
	};
	const dayOff = (w: string | null | undefined) =>
		w ? ` Note: ${formatDay(to)} is ${w === 'holiday' ? 'a holiday' : 'not a working day'}.` : '';

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!request || mutator.busy) return;
		const r = request;
		const recording = mode === 'record' && canRecord;
		tried = true;
		message = '';
		if (toError || reasonError) {
			await tick();
			document.querySelector<HTMLElement>('.new-date [aria-invalid="true"]')?.focus();
			return;
		}
		const agreed = recording ? await agreement?.agreed() : undefined;
		if (recording && !agreed) return;
		const base = `/api/projects/${r.projectId}/date-changes`;
		const result = await mutator.run<{ warning?: string | null }>(
			() =>
				sendJson(fetch, 'POST', recording ? `${base}/record` : base, {
					milestone_id: r.milestoneId,
					kind,
					to_date: kind === 'move' ? to : undefined,
					reason: reason.trim(),
					...(agreed ? { agreed } : {})
				}),
			{
				messages: MESSAGES,
				done: (d) =>
					recording ? `The agreed change is recorded.${dayOff(d?.warning)}` : `Asked the client. ${planNotified(sending, reach)}${dayOff(d?.warning)}`
			}
		);
		if (result.status === 'ok') onclose();
		else message = messageOf(result, { confirmed: true });
	}

	const guard = guardedClose({
		open: () => request !== null,
		busy: () => mutator.busy,
		dirty: () => `${to}|${reason}` !== before || agreedTouched,
		close: () => onclose()
	});
</script>

<svelte:window onkeydowncapture={guard.escape} />

<Dialog open={request !== null} {title} class="new-date" dismissible={false}>
	{#if request}
		<form class="ui-form" onsubmit={submit} oninput={() => (message = '')} onchange={() => (message = '')} novalidate>
			{#if canRecord}
				<fieldset>
					<legend class="sr-only">How the client approves it</legend>
					<label><input type="radio" name="date-mode" value="ask" bind:group={mode} />Ask the client</label>
					<label><input type="radio" name="date-mode" value="record" bind:group={mode} />They already agreed</label>
				</fieldset>
			{/if}
			{#if kind === 'move'}
				<Field label="New date" width="date" hint="Agreed now: {rowDay(request.agreed)}" error={tried ? toError : ''}>
					{#snippet children(a)}<DatePicker bind:value={to} label="New date" onValueChange={() => (message = '')} {...a.kit} />{/snippet}
				</Field>
			{/if}
			<Field label="Reason for the client" width="full" error={tried ? reasonError : ''}>
				{#snippet children(a)}<input class="input" type="text" name="reason" maxlength="500" bind:value={reason} {...a.input} />{/snippet}
			</Field>
			{#if mode === 'record' && canRecord}
				{#if kind !== 'move' || to}<p data-testid="date-effect">{decisionEffect(kind, request.name, request.agreed, to, true)}</p>{/if}
				<AgreedFields bind:this={agreement} bind:touched={agreedTouched} min={request.min} />
				<p class="small" data-testid="record-permanent">
					The client sees this. It can't be undone. To correct it, record a new answer: both stay in the history.
				</p>
			{:else if kind === 'move'}
				<p class="small" data-testid="request-move-effect">When the client agrees, the milestone's end moves to the new date. Until then nothing moves.</p>
			{:else}
				<p class="small">
					It stays in the plan with its agreed date until they approve. If they do, {kind === 'remove'
						? 'it is removed with its tasks'
						: 'it becomes internal without an agreed date'} and the plan reopens: you then send it to them again to confirm.
				</p>
			{/if}
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={guard.cancel}>Cancel</button>
				<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>
					{mode === 'record' && canRecord ? 'Record agreed change' : 'Send request'}
				</button>
			</div>
		</form>
	{/if}
</Dialog>

<style>
	form {
		display: grid;
		gap: var(--space-4);
	}
	/* The container owns the gap. */
	form :global(.fld + .fld) {
		margin: 0;
	}
	form p {
		margin: 0;
	}
	fieldset {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-5);
		margin: 0;
		padding: 0;
		border: 0;
	}
	fieldset label {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		color: var(--text-strong);
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.ui-dialog__actions {
		margin-top: 0;
	}
</style>
