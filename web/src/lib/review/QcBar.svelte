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
	import { watchQc } from './qc-watch';
	import { endedNote, NEEDS_COMMENT, QC_MESSAGES, type QcView } from './qc-rules';

	let {
		projectId,
		versionId,
		qc,
		hasComment = false,
		holding = $bindable(false),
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
		onsave: (body: string) => Promise<string>;
		onanswered: () => void;
	} = $props();

	const mutator = useMutator();
	let text = $state('');
	let message = $state('');
	let box: HTMLTextAreaElement | undefined = $state();
	const open = $derived(qc.state === 'asked' && qc.checker_is_me);
	const ended = $derived(open ? '' : endedNote(qc.state));
	$effect(() => {
		holding = text.trim() !== '';
		watchQc({ version: versionId, text });
	});

	async function saveText(): Promise<boolean> {
		const body = text.trim();
		if (!body) return true;
		const err = await onsave(body);
		if (err) {
			message = err;
			return false;
		}
		text = '';
		return true;
	}

	async function add() {
		if (mutator.busy || !open) return;
		message = '';
		if (!text.trim()) {
			message = 'Write a comment first.';
			box?.focus();
			return;
		}
		await saveText();
	}

	async function answer(passed: boolean) {
		if (mutator.busy || !open) return;
		message = '';
		if (!passed && !text.trim() && !hasComment) {
			message = NEEDS_COMMENT;
			box?.focus();
			return;
		}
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
		else if (result.status === 'ok') {
			watchQc(null);
			onanswered();
		}
	}
</script>

<section class="qc" aria-label="Check this draft" data-testid="qc-bar">
	<p class="only">Only the studio sees this</p>
	{#if qc.look_at}<p class="look" data-testid="qc-look">Look at: {qc.look_at}</p>{/if}
	{#if ended}<p class="ended" role="status" data-testid="qc-ended">{ended}</p>{/if}
	{#if open || text.trim()}
		<label for="qc-text-{qc.id}">Add a comment. Only the studio sees it.</label>
		<textarea id="qc-text-{qc.id}" class="input" rows="2" bind:value={text} bind:this={box} data-testid="qc-text"></textarea>
		<div class="add">
			<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => void add()} data-testid="qc-add">Add comment</button>
		</div>
		<FormMessage {message} />
	{/if}
</section>
{#if open}
	<ActionBar
		label="Check"
		note={`Asked by ${qc.asked_by}`}
		main={{ label: 'Passed', onclick: () => void answer(true), busy: mutator.busy, testid: 'qc-pass' }}
		second={{ label: 'Needs work', onclick: () => void answer(false), testid: 'qc-needs' }}
		testid="qc-actions"
	/>
{/if}

<style>
	.qc {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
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
	.only {
		color: var(--text-strong);
		font-weight: 600;
	}
	.look {
		color: var(--text-strong);
	}
</style>
