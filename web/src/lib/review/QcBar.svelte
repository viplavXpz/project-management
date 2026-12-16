<!--
	The checker's foot of the review room: one box for a comment that only the studio sees, "Add comment",
	"Needs work" and the one main button, "Passed". It holds what was typed itself, so a refusal, a live
	update of the page or the request ending under the checker's hands never costs the words: the box
	stays, and a line says why nothing can be answered now. "Needs work" wants words, either in the box
	or as a comment of the checker's already on this draft (`hasComment`); without any it says so.
	`onsave` posts a comment and answers with a refusal in words, or '' when it was saved.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import ActionBar from '$lib/ui/ActionBar.svelte';
	import { onDestroy } from 'svelte';
	import { keepDraft, readDraft } from './draft-store';
	import { forgetQcSoon, watchQc } from './qc-watch';
	import type { QcWatch } from './qc-rules';
	import { endedNote, NEEDS_COMMENT, QC_MESSAGES, sameCheck, type QcView } from './qc-rules';

	let {
		projectId,
		versionId,
		qc,
		hasComment = false,
		holding = $bindable(false),
		userId,
		onsave,
		onanswered
	}: {
		projectId: string;
		versionId: string;
		qc: QcView;
		/** The checker already wrote a studio comment on this draft since being asked. */
		hasComment?: boolean;
		/** Words are waiting in the box: the page keeps this bar while that is so. */
		holding?: boolean;
		/** Who is typing: the words are kept for this person only. */
		userId: string;
		onsave: (body: string) => Promise<string>;
		onanswered: () => void;
	} = $props();

	const mutator = useMutator();
	// Kept in the tab like the composer's text: a reload or a sign-in does not cost it.
	// svelte-ignore state_referenced_locally
	const key = `qc:${versionId}`;
	// svelte-ignore state_referenced_locally
	let text = $state(readDraft(userId, key));
	let message = $state('');
	let box: HTMLTextAreaElement | undefined = $state();
	const open = $derived(qc.state === 'asked' && qc.checker_is_me);
	let answering = '';
	$effect.pre(() => {
		if (open) answering = qc.id;
	});
	const ended = $derived(open ? '' : endedNote(qc.state, sameCheck(qc, answering)));
	// One flag over the whole of add / answer (the comment, then the answer): a second press waits.
	let sending = $state(false);
	let watch: QcWatch | null = null;
	$effect(() => {
		holding = text.trim() !== '';
		keepDraft(userId, key, text);
		watch = { version: versionId, text, user: userId };
		watchQc(watch);
	});
	// The room may be taken away under the checker (a guest's access ends with the request): the error
	// page reads the words first; later they are forgotten.
	onDestroy(() => forgetQcSoon(watch));

	/** Post the words; they leave the box only when the server has them (a skipped save is not a save). */
	async function saveText(): Promise<boolean> {
		const sent = text;
		const body = sent.trim();
		if (!body) return true;
		const err = await onsave(body);
		if (err) {
			message = err;
			return false;
		}
		// Words typed meanwhile stay.
		if (text === sent) text = '';
		return true;
	}

	async function add() {
		if (sending || !open) return;
		message = '';
		if (!text.trim()) {
			message = 'Write a comment first.';
			box?.focus();
			return;
		}
		sending = true;
		try {
			await saveText();
		} finally {
			sending = false;
		}
	}

	async function answer(passed: boolean) {
		if (sending || !open) return;
		message = '';
		if (!passed && !text.trim() && !hasComment) {
			message = NEEDS_COMMENT;
			box?.focus();
			return;
		}
		sending = true;
		try {
			await send(passed);
		} finally {
			sending = false;
		}
	}

	async function send(passed: boolean) {
		if (!(await saveText())) return;
		const result = await mutator.run(
			() =>
				sendJson(
					fetch,
					'POST',
					`/api/projects/${encodeURIComponent(projectId)}/versions/${encodeURIComponent(versionId)}/qc/${encodeURIComponent(qc.id)}/answer`,
					{ passed }
				),
			{ invalidate: false, messages: QC_MESSAGES, done: `${qc.asked_by.split(/\s+/)[0]} has been told` }
		);
		if (result.status === 'error') message = messageOf(result);
		else if (result.status === 'skipped') message = 'Another change was still being saved. Press it again.';
		else if (result.status === 'ok') {
			watchQc(null);
			onanswered();
		}
	}
</script>

<section class="qc" aria-label="Check this draft" data-testid="qc-bar">
	{#if open && qc.look_at}<p class="look" data-testid="qc-look">Look at: {qc.look_at}</p>{/if}
	{#if ended}<p class="ended" role="status" data-testid="qc-ended">{ended}</p>{/if}
	{#if open || text.trim()}
		<label for="qc-text-{qc.id}">{open ? 'Your comment (studio only: the client never sees it)' : 'What you wrote'}</label>
		<textarea id="qc-text-{qc.id}" class="input" rows="2" bind:value={text} bind:this={box} data-testid="qc-text"></textarea>
		{#if open}<div class="add">
			<button type="button" class="btn quiet" aria-disabled={sending ? 'true' : undefined} onclick={() => void add()} data-testid="qc-add">Add comment</button>
		</div>{/if}
		<FormMessage {message} />
	{/if}
</section>
{#if open}
	<ActionBar
		label="Check"
		note={`Asked by ${qc.asked_by}`}
		main={{ label: 'Passed', onclick: () => void answer(true), busy: sending, testid: 'qc-pass' }}
		second={{ label: 'Needs work', onclick: () => void answer(false), testid: 'qc-needs' }}
		testid="qc-actions"
	/>
{/if}

<style>
	.qc {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		/* The comments scroll under this edge. */
		border-top: 1px solid var(--border);
	}
	.qc p,
	.qc label {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.add {
		display: flex;
		justify-content: flex-start;
	}
	.look {
		color: var(--text-strong);
	}
</style>
