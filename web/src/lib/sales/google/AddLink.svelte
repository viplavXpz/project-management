<script lang="ts">
	/**
	 * "Add link" under a message: asks for the words (the selection, if there was one) and the
	 * address, then hands `[words](address)` to the box, which puts it where the caret was.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import { linkText, newLinkProblem } from './links';

	let { selection, oninsert }: {
		/** The words selected in the box now. */
		selection: () => string;
		oninsert: (link: string) => void;
	} = $props();

	let open = $state(false);
	let words = $state('');
	let address = $state('');
	let problem = $state<{ words?: string; address?: string } | null>(null);
	let addressBox = $state<HTMLInputElement>();
	let wordsBox = $state<HTMLInputElement>();

	function start() {
		words = selection().replace(/[[\]]/g, '').replace(/\s+/g, ' ').trim();
		address = '';
		problem = null;
		open = true;
	}

	function add(event: SubmitEvent) {
		event.preventDefault();
		event.stopPropagation();
		problem = newLinkProblem(words, address);
		if (problem) return;
		open = false;
		oninsert(linkText(words, address));
	}
</script>

<button type="button" class="btn text small add" onclick={start} data-testid="add-link">Add link</button>

<Dialog bind:open title="Add a link" size="sm" initialFocus={() => (words ? addressBox : wordsBox)}>
	<form class="ui-form" onsubmit={add} novalidate data-testid="link-form">
		<Field label="Words to click" error={problem?.words}>
			{#snippet children(a)}<input class="input" type="text" maxlength="200" bind:value={words} bind:this={wordsBox} {...a.input} data-testid="link-words" />{/snippet}
		</Field>
		<Field label="Address" error={problem?.address}>
			{#snippet children(a)}<input class="input" type="url" maxlength="2000" placeholder="https://" bind:value={address} bind:this={addressBox} {...a.input} data-testid="link-address" />{/snippet}
		</Field>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" data-testid="link-add">Add link</button>
		</div>
	</form>
</Dialog>

<style>
	.add {
		justify-self: start;
	}
</style>
