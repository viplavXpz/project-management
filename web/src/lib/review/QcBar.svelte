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
	import { onDestroy, onMount, tick } from 'svelte';
	import { keepDraft, readDraft } from './draft-store';
	import { forgetQcSoon, watchQc } from './qc-watch';
	import type { QcWatch } from './qc-rules';
	import { endedNote, NEEDS_COMMENT, QC_MESSAGES, sameCheck, type QcView } from './qc-rules';
	import { qcBoxShown } from './room-rules';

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
	// Round 4 (7.5): on a phone the box waits behind "Add comment", so the draft keeps the screen.
	// Round 6 (ui 12): "Asked by" stays in the bar's note and the button keeps its one label, open or not.
	let phone = $state(false);
	let writing = $state(false);
	onMount(() => {
		const q = matchMedia('(max-width: 767px)');
		const read = () => (phone = q.matches);
		read();
		q.addEventListener('change', read);
		return () => q.removeEventListener('change', read);
	});
	const shown = $derived(qcBoxShown({ phone, open, writing, text }));
	/** Open the box (on a phone) and put the cursor in it. */
	async function write() {
		writing = true;
		await tick();
		box?.focus();
		aboveBarSoon();
	}
	// On a phone the room's column scrolls as a whole under the fixed bar (round 5, 7.1): the box, its
	// button and a line saying what is missing are brought up above the bar.
	let section: HTMLElement | undefined = $state();
	function aboveBar() {
		if (!phone || !section) return;
		const bar = document.querySelector('[data-testid="qc-actions"]');
		const column = section.closest('aside');
		if (!bar || !column) return;
		const over = section.getBoundingClientRect().bottom - bar.getBoundingClientRect().top;
		if (over > 0) column.scrollBy({ top: over });
	}
	/** After the page has taken its new height (the box opened, or a line under it came). */
	function aboveBarSoon() {
		requestAnimationFrame(() => requestAnimationFrame(aboveBar));
	}
	$effect(() => {
		if (message) aboveBarSoon();
	});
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
			void write();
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
			void write();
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

<section class="qc" aria-label="Check this draft" data-testid="qc-bar" bind:this={section}>
	{#if open && qc.look_at}<p class="look" data-testid="qc-look">Look at: {qc.look_at}</p>{/if}
	{#if ended}<p class="ended" role="status" data-testid="qc-ended">{ended}</p>{/if}
	{#if shown}
		<label for="qc-text-{qc.id}">{open ? 'Your comment (studio only: the client never sees it)' : 'What you wrote'}</label>
		<textarea id="qc-text-{qc.id}" class="input" rows="2" bind:value={text} bind:this={box} data-testid="qc-text"></textarea>
		{#if open}<div class="add">
			<button type="button" class="btn quiet" aria-disabled={sending ? 'true' : undefined} onclick={() => void add()} data-testid="qc-add">Add comment</button>
		</div>{/if}
	{:else if open}
		<div class="add">
			<button type="button" class="btn quiet" onclick={() => void write()} data-testid="qc-write">Add comment</button>
		</div>
	{/if}
	{#if open || text.trim()}<FormMessage {message} />{/if}
</section>
{#if open}
	<ActionBar
		label="Check"
		note={`Asked by ${qc.asked_by}`}
		main={{ label: 'Pass', onclick: () => void answer(true), busy: sending, testid: 'qc-pass' }}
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
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-start;
		gap: var(--space-2) var(--space-3);
	}
	.look {
		color: var(--text-strong);
	}
	/* While this box stands in the room's comment column (the room has no "Add a general comment"
	   then), the column's ⋯ needs no line of its own: it sits at the right of the first heading,
	   "What the client asked for" (round 5, 7.9 / ui S1). Only when that heading comes first. */
	:global(aside:has(> [data-testid='qc-bar']) [data-comments-scroll] > .head:not(:has(p, .add-general, .btn.text)):has(+ [data-testid='addresses-picker'])) {
		position: absolute;
		top: 0;
		right: 0;
		z-index: 2;
		min-height: var(--hit);
		padding: 0 var(--space-2);
	}
	:global(aside:has(> [data-testid='qc-bar']) [data-comments-scroll] > .head:not(:has(p, .add-general, .btn.text)) + [data-testid='addresses-picker']) {
		padding-top: 0;
	}
	:global(aside:has(> [data-testid='qc-bar']) [data-comments-scroll] > .head:not(:has(p, .add-general, .btn.text)) + [data-testid='addresses-picker'] h3) {
		display: flex;
		align-items: center;
		min-height: var(--hit);
		padding-inline-end: calc(var(--hit) + var(--space-3));
	}
	/* On a phone the box takes room from the column above it, whose list shrank to one ask and then
	   to none as the box opened (round 5, 7.1 / ui B1). While the box is there the column scrolls as
	   a whole instead: the asks keep their height, and the box follows them. */
	@media (max-width: 767px) {
		:global(aside:has(> [data-testid='qc-bar'])) {
			overflow-y: auto;
			overscroll-behavior: contain;
		}
		/* Nothing in it shrinks: not the list, and not the room the fixed bar keeps at its foot. */
		:global(aside:has(> [data-testid='qc-bar']) > *) {
			flex-shrink: 0;
		}
		:global(aside:has(> [data-testid='qc-bar']) > [data-comments-scroll]) {
			flex: none;
			overflow: visible;
		}
	}
</style>
