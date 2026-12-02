<!--
	Where "Client said…" opens from the review room (see `said-adapter.ts`: W3 replaces what is in here
	with its sheet). For now: what did they say, then the record dialogs that exist.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import RecordFeedbackDialog from './RecordFeedbackDialog.svelte';
	import { recordAnswerOpen } from './review-rules';
	import { recordApproval, type SaidContext } from './said-adapter';

	let { context }: { context: SaidContext } = $props();

	const mutator = useMutator();
	let choosing = $state(false);
	let recording = $state(false);
	let trigger: HTMLElement | null = null;

	const answers = $derived(
		recordAnswerOpen({
			logged: context.panel.logged.length,
			checkable: context.panel.checkable.length,
			approvable: context.items.filter((i) => !i.approved).length
		})
	);

	export function open(what?: 'changes') {
		trigger = document.activeElement as HTMLElement | null;
		if (what === 'changes') recording = true;
		else choosing = true;
	}
	async function approved() {
		choosing = false;
		await recordApproval(mutator, context, trigger);
	}
</script>

<Dialog bind:open={choosing} title="What did the client say?" size="sm">
	<div class="choices">
		<button type="button" class="btn quiet" data-testid="record-approval" onclick={approved}>Approved {context.versionLabel}</button>
		<button
			type="button"
			class="btn quiet"
			data-testid="said-changes"
			onclick={() => {
				choosing = false;
				context.onwrite();
			}}>Changes: write them down</button
		>
		{#if answers}
			<button
				type="button"
				class="btn quiet"
				data-testid="said-answers"
				onclick={() => {
					choosing = false;
					recording = true;
				}}>What they checked or approved</button
			>
		{/if}
	</div>
	<div class="ui-dialog__actions"><button type="button" class="btn text" onclick={() => (choosing = false)}>Cancel</button></div>
</Dialog>

<RecordFeedbackDialog
	bind:open={recording}
	projectId={context.projectId}
	versionId={context.versionId}
	panel={context.panel}
	comments={context.comments}
	items={context.items}
	min={context.min}
	onrecorded={context.onrecorded}
/>

<style>
	.choices {
		display: grid;
		gap: var(--space-2);
	}
</style>
