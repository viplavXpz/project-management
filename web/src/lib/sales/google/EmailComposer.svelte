<script lang="ts">
	/**
	 * Write an email to one person from the rep's own address: a template to start from (filled in
	 * for the person), subject, message, Send. Send is disabled with the reason when the email
	 * cannot go. `threadId` replies inside one of the rep's own threads.
	 *
	 * A template's files go with it (17 Dec: the brochure is the "Brochure" template's PDF): they
	 * are listed above Send, each can be opened, or taken off this one email. "Email the brochure"
	 * elsewhere on the lead page asks for a template (`compose-request`); it is chosen here once.
	 * After an email with files, one click sends the WhatsApp follow-up.
	 *
	 * A template never replaces words the rep typed without asking first (review, 17 Dec). A
	 * large email Gmail is still taking when the request's time runs out answers `202 sending`:
	 * the box empties and says it shows in Activity once Gmail has it.
	 */
	import { postJson } from '$lib/api/client';
	import Icon from '$lib/ui/Icon.svelte';
	import Menu from '$lib/ui/Menu.svelte';
	import { CHEVRON_DOWN } from '$lib/ui/icons';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { tick, untrack } from 'svelte';
	import { applyTemplate, emptyFieldRefusal, overwritesDraft, sendBlock, sendRequest, WHY_NOT } from './composer';
	import { clearRequest, requestedTemplate } from './compose-request.svelte';
	import { insertCode } from './template-codes';
	import { fileHref, fileLabel } from './files';
	import AddLink from './AddLink.svelte';
	import FilesFollowUp from './FilesFollowUp.svelte';
	import type { EmailView, TemplateFile } from './types';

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
	let bodyBox = $state<HTMLTextAreaElement>();
	let templateId = $state('');
	let warning = $state<string | null>(null);
	let files = $state<TemplateFile[]>([]);
	let message = $state('');
	/** The last email went with files: the WhatsApp follow-up is offered. */
	let sentFiles = $state(false);
	/** What the last template put in the box: words still as it left them are not the rep's. */
	let applied: { subject: string; body: string } | null = null;
	const mutator = createMutator();

	const emailTemplates = $derived(view.templates);
	const blocked = $derived(sendBlock(view, { subject, body }));
	const replyTo = $derived(view.threads.find((t) => t.id === threadId) ?? null);
	const chosen = $derived(emailTemplates.find((t) => t.id === templateId)?.name ?? '');
	const templateItems = $derived(
		[{ id: '', name: 'No template' }, ...emailTemplates].map((t) => ({ label: t.name, onselect: () => void pickTemplate(t.id) }))
	);
	let formEl = $state<HTMLFormElement>();

	/** "Email the brochure" from the menu or the outcome card: once the template is in, the lead
	 *  page's box comes into view, with its file and Send. */
	async function showBox() {
		await tick();
		const box = formEl?.closest('[data-testid="activity-composer"]');
		if (!box) return;
		requestAnimationFrame(() => {
			const tall = box.getBoundingClientRect().height + 32 > window.innerHeight;
			box.scrollIntoView({ block: tall ? 'end' : 'center', behavior: 'smooth' });
		});
	}

	function choose(id: string) {
		templateId = id;
		sentFiles = false;
		const t = emailTemplates.find((x) => x.id === id);
		if (!t) {
			warning = null;
			files = [];
			return;
		}
		const d = applyTemplate(t);
		subject = d.subject;
		body = d.body;
		warning = d.warning;
		files = d.files;
		applied = { subject: d.subject, body: d.body };
	}

	/** Choose a template, asking first when it would replace words the rep typed. */
	async function pickTemplate(id: string) {
		if (overwritesDraft({ subject, body }, applied)) {
			const ok = await confirmAction({
				title: 'Replace what you wrote?',
				body: 'The template’s subject and message take the place of what is in the box now.',
				confirmLabel: 'Use the template',
				cancelLabel: 'Keep my words'
			});
			if (!ok) return;
		}
		choose(id);
	}

	// "Email the brochure": the template asked for, once.
	$effect(() => {
		const wanted = requestedTemplate(personId);
		if (!wanted || !emailTemplates.some((t) => t.id === wanted)) return;
		untrack(() => {
			clearRequest();
			void pickTemplate(wanted).then(showBox);
		});
	});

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

	const selectedWords = () => (bodyBox ? body.slice(bodyBox.selectionStart, bodyBox.selectionEnd) : '');
	/** A link over the selection, or where the caret was. */
	function addLink(link: string) {
		body = insertCode(body, bodyBox?.selectionStart ?? null, bodyBox?.selectionEnd ?? null, link).text;
	}

	async function send(event: SubmitEvent) {
		event.preventDefault();
		if (blocked) return;
		message = '';
		const withFiles = templateId !== '' && files.length > 0;
		const to = view.address ?? view.name;
		const result = await mutator.run<{ next_action_cleared?: boolean; state?: string }>(
			() => postJson(fetch, `/api/sales/email/${personId}/send`, sendRequest({ subject, body, templateId: templateId || null, files }, threadId)),
			{
				done: (d) => (d?.state === 'sending' ? `Sending to ${to}. It shows in Activity once Gmail has it.` : `Email sent to ${to}`),
				invalidate: false,
				messages: {
					...WHY_NOT,
					request_in_progress: 'This email is already being sent.',
					mail_limit: 'Your Gmail account has reached its sending limit for today. Try again tomorrow, or ask an Admin.',
					may_have_sent: 'Gmail did not answer in time, so this email may have gone. Check Sent in Gmail before sending it again.',
					empty_merge_field: 'A merge field in this email is empty. Fill it in or add a fallback.',
					unknown_attachment: 'A file of this template was removed meanwhile. Choose the template again.',
					files_too_large: 'The files are more than Gmail sends in one email. Take one off.'
				},
				onOk: (d) => {
					subject = '';
					body = '';
					templateId = '';
					warning = null;
					files = [];
					applied = null;
					sentFiles = withFiles;
					threadId = null;
					onsent?.(d?.next_action_cleared === true);
				}
			}
		);
		message = messageOf(result);
		// A link the server would not send: its own sentence names it.
		if (result.status === 'error' && result.code === 'invalid_link') {
			const said = (await result.res?.clone().json().catch(() => null)) as { message?: string } | null;
			message = said?.message ?? 'A link in this email is not complete. Check it and try again.';
		}
		// A code with nothing to fill it, caught by the server after all: its own sentence names it.
		if (result.status === 'error' && result.code === 'empty_merge_field') {
			let said: { message?: string; label?: string } | null = null;
			try {
				said = (await result.res?.clone().json()) ?? null;
			} catch {
				said = null;
			}
			message = emptyFieldRefusal(said);
		}
	}
</script>

<form class="ui-form composer" onsubmit={send} novalidate bind:this={formEl} data-testid="email-composer">
	{#if replyTo}
		<p class="reply">
			Replying in “{replyTo.subject}”.
			<button type="button" class="btn quiet small" onclick={() => (threadId = null)}>New email instead</button>
		</p>
	{/if}
	{#if warning}
		<p class="warning" role="status" data-testid="template-warning">{warning}</p>
	{/if}
	<input class="input" type="text" maxlength="300" bind:value={subject} aria-label="Subject" placeholder="Subject" data-testid="email-subject" />
	<textarea class="input message" rows="4" bind:value={body} bind:this={bodyBox} aria-label="Message" placeholder="Write a message" data-testid="email-body"></textarea>
	<FormMessage {message} />
	{#if sentFiles}<FilesFollowUp {personId} first={view.name.split(/\s+/)[0] || view.name} />{/if}
	<!-- One foot: the template, a link and the files on the left, Send on the right. -->
	<div class="foot">
		{#if emailTemplates.length > 0}
			<Menu label="Template: {chosen || 'none'}" items={templateItems}>
				{#snippet trigger({ props })}
					<button {...props} type="button" class="btn quiet small template" data-testid="email-template">
						<span class="template-name">{chosen || 'Template'}</span>
						<Icon path={CHEVRON_DOWN} size={14} />
					</button>
				{/snippet}
			</Menu>
		{/if}
		<AddLink selection={selectedWords} oninsert={addLink} />
		{#if files.length > 0}
			<div class="files" role="group" aria-label="Files that go with it" data-testid="email-files">
				<ul>
					{#each files as f (f.id)}
						<li data-testid="email-file">
							<a href={fileHref(templateId, f.id)} target="_blank" rel="noopener noreferrer">{fileLabel(f)}</a>
							<button
								type="button"
								class="btn text small"
								aria-label="Take {f.file_name} off this email"
								onclick={() => (files = files.filter((x) => x.id !== f.id))}
								data-testid="email-file-remove">Remove</button
							>
						</li>
					{/each}
				</ul>
			</div>
		{/if}
		<div class="send">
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
	</div>
</form>

<style>
	.composer.ui-form {
		max-width: none;
		gap: var(--space-2);
		margin-top: 0;
	}
	/* Four rows, and it grows as the rep types, up to ten. */
	.message {
		field-sizing: content;
		min-height: calc(4lh + 2 * var(--space-2) + 2px);
		max-height: calc(10lh + 2 * var(--space-2) + 2px);
		resize: vertical;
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
	.foot {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.template {
		gap: var(--space-1);
		max-width: 14rem;
	}
	.template-name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.send {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2) var(--space-3);
		margin-left: auto;
	}
	.why {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.files {
		min-width: 0;
		font: var(--t-label);
		font-weight: 400;
	}
	.files ul {
		margin: 0;
		padding: 0;
		list-style: none;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
	}
	.files li {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		padding: 0 var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		overflow-wrap: anywhere;
	}
</style>
