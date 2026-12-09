<script lang="ts">
	/**
	 * The box under the thread (design §8.4). Inside the 24 hours: a text box (Enter sends,
	 * Shift+Enter makes a new line) with "Send a template instead" behind it. Outside them: only
	 * the template picker, because Meta takes nothing else. When the person cannot be written to,
	 * a sentence says why.
	 */
	import { tick } from 'svelte';
	import { blockText, canSubmit, composerMode, keyAction } from './composer';
	import TemplatePicker from './TemplatePicker.svelte';
	import { windowLine } from './window';
	import type { WaThread } from './types';

	let {
		thread,
		sending = false,
		autofocus = false,
		onsend,
		ontemplate
	}: {
		thread: WaThread;
		sending?: boolean;
		/** Open with the box ready (or the template list, outside the window). */
		autofocus?: boolean;
		onsend: (text: string) => Promise<boolean> | boolean;
		ontemplate: (name: string) => void;
	} = $props();

	let text = $state('');
	let asTemplate = $state(false);
	let box = $state<HTMLTextAreaElement>();

	const mode = $derived(composerMode(thread));

	$effect(() => {
		if (autofocus && mode === 'text') void tick().then(() => box?.focus());
	});

	async function submit() {
		if (!canSubmit(text, sending, mode)) return;
		const sent = await onsend(text.trim());
		if (sent) {
			text = '';
			await tick();
			box?.focus();
		}
	}

	function onkeydown(e: KeyboardEvent) {
		const action = keyAction(e);
		if (action === 'send') {
			e.preventDefault();
			void submit();
		}
	}
</script>

<div class="composer" data-testid="wa-composer">
	{#if mode === 'blocked'}
		<p class="muted note" role="status">{blockText(thread.send_block)}</p>
	{:else}
		<p class="window" class:closed={mode === 'template'} data-testid="wa-window">{windowLine(thread.window)}</p>
		{#if mode === 'text' && !asTemplate}
			<div class="row">
				<label class="sr" for="wa-text">Message</label>
				<textarea id="wa-text" class="input" rows="2" bind:this={box} bind:value={text} {onkeydown} placeholder="Write a message" data-testid="wa-text"></textarea>
				<button type="button" class="btn" disabled={!canSubmit(text, sending, mode)} onclick={submit} data-testid="wa-send">
					{sending ? 'Sending…' : 'Send'}
				</button>
			</div>
			<button type="button" class="btn text small" onclick={() => (asTemplate = true)}>Send a template instead</button>
		{:else}
			{#if mode === 'text'}
				<button type="button" class="btn text small" onclick={() => (asTemplate = false)}>Write a message instead</button>
			{/if}
			<TemplatePicker templates={thread.templates} {sending} onpick={ontemplate} />
		{/if}
	{/if}
</div>

<style>
	.composer {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3);
		border-top: 1px solid var(--border);
	}
	.window {
		margin: 0;
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.window.closed {
		color: var(--text);
	}
	.note {
		margin: 0;
	}
	.row {
		display: flex;
		gap: var(--space-2);
		align-items: flex-end;
	}
	textarea {
		flex: 1;
		resize: vertical;
		min-height: 3rem;
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
</style>
