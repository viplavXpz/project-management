<script lang="ts">
	/**
	 * Write an email to one person from the rep's own address: a template to start from (filled in
	 * for the person), subject, message, Send. Send is disabled with the reason when the email
	 * cannot go. `threadId` replies inside one of the rep's own threads.
	 */
	import { postJson } from '$lib/api/client';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { applyTemplate, sendBlock, WHY_NOT } from './composer';
	import type { EmailView } from './types';

	let {
		personId,
		view,
		threadId = $bindable(null),
		onsent,
		followUp = false
	}: {
		personId: string;
		view: EmailView;
		/** Reply in this thread (one of the rep's own); null starts a new one. */
		threadId?: string | null;
		/** Sent; `actionDone` when it did the lead's due Email next action (CRM feedback, 14 Dec). */
		onsent?: (actionDone?: boolean) => void;
		/** Opened for a due Email next action: start from the follow-up template. */
		followUp?: boolean;
	} = $props();

	let subject = $state('');
	let body = $state('');
	let templateId = $state('');
	let warning = $state<string | null>(null);
	let message = $state('');
	const mutator = createMutator();

	const emailTemplates = $derived(view.templates.filter((t) => t.kind === 'email'));
	const blocked = $derived(sendBlock(view, { subject, body }));
	const replyTo = $derived(view.threads.find((t) => t.id === threadId) ?? null);

	function choose(id: string) {
		templateId = id;
		const t = emailTemplates.find((x) => x.id === id);
		if (!t) {
			warning = null;
			return;
		}
		const d = applyTemplate(t);
		subject = d.subject;
		body = d.body;
		warning = d.warning;
	}

	$effect(() => {
		if (replyTo && subject === '') subject = /^re:/i.test(replyTo.subject) ? replyTo.subject : `Re: ${replyTo.subject}`;
	});

	// A due Email next action opens with the follow-up template, once.
	let followUpUsed = false;
	$effect(() => {
		if (!followUp || followUpUsed) return;
		const t = emailTemplates.find((x) => x.for_follow_ups);
		followUpUsed = true;
		if (t && subject === '' && body === '') choose(t.id);
	});

	async function send(event: SubmitEvent) {
		event.preventDefault();
		if (blocked) return;
		message = '';
		const result = await mutator.run<{ next_action_cleared?: boolean }>(
			() =>
				postJson(fetch, `/api/sales/email/${personId}/send`, {
					subject: subject.trim(),
					body,
					...(threadId ? { thread_id: threadId } : {}),
					...(templateId ? { template_id: templateId } : {})
				}),
			{
				done: `Email sent to ${view.address ?? view.name}`,
				invalidate: false,
				messages: { ...WHY_NOT, request_in_progress: 'This email is already being sent.' },
				onOk: (d) => {
					subject = '';
					body = '';
					templateId = '';
					warning = null;
					threadId = null;
					onsent?.(d?.next_action_cleared === true);
				}
			}
		);
		message = messageOf(result);
	}
</script>

<form class="ui-form composer" onsubmit={send} novalidate data-testid="email-composer">
	{#if replyTo}
		<p class="reply">
			Replying in “{replyTo.subject}”.
			<button type="button" class="btn quiet" onclick={() => (threadId = null)}>New email instead</button>
		</p>
	{/if}
	{#if emailTemplates.length > 0}
		<Field label="Start from a template" optional>
			{#snippet children(a)}
				<Select value={templateId} options={[{ value: '', label: 'No template' }, ...emailTemplates.map((t) => ({ value: t.id, label: t.name }))]} onValueChange={choose} testid="email-template" {...a.kit} />
			{/snippet}
		</Field>
	{/if}
	{#if warning}
		<p class="warning" role="status" data-testid="template-warning">{warning}</p>
	{/if}
	<Field label="Subject">
		{#snippet children(a)}<input class="input" type="text" maxlength="300" bind:value={subject} {...a.input} data-testid="email-subject" />{/snippet}
	</Field>
	<Field label="Message" width="full">
		{#snippet children(a)}<textarea class="input" rows="8" bind:value={body} {...a.input} data-testid="email-body"></textarea>{/snippet}
	</Field>
	<FormMessage {message} />
	<div class="actions">
		{#if blocked}<span class="why" id="email-send-why" data-testid="email-send-why">{blocked}</span>{/if}
		<button
			type="submit"
			class="btn"
			disabled={!!blocked}
			aria-describedby={blocked ? 'email-send-why' : undefined}
			aria-disabled={mutator.busy ? 'true' : undefined}
			data-testid="email-send">Send</button
		>
	</div>
</form>

<style>
	.composer {
		margin-top: var(--space-4);
	}
	.warning {
		margin: 0;
		color: var(--warning);
	}
	.reply {
		margin: 0;
		color: var(--text-2);
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.actions {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.why {
		color: var(--text-2);
	}
</style>
