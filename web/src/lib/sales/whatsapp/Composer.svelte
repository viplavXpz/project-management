<script lang="ts">
	/**
	 * The box under the thread (design §8.4). Inside the 24 hours: a text box (Enter sends,
	 * Shift+Enter makes a new line) with "Send a template instead" behind it. Outside them: only
	 * the template picker, because Meta takes nothing else. When the person cannot be written to,
	 * a sentence says why.
	 *
	 * The foot is the Activity box's (owner, 17 Dec): the other way to write on the left, Send on
	 * the right. `bare` inside that box: no frame of its own, and the 24-hour line is the box's.
	 */
	import { onDestroy, tick } from 'svelte';
	import { blockText, canSubmit, composerMode, keyAction } from './composer';
	import TemplatePicker from './TemplatePicker.svelte';
	import { windowLine } from './window';
	import type { WaThread } from './types';

	let {
		thread,
		sending = false,
		sendingTemplate = null,
		autofocus = false,
		bare = false,
		onsend,
		ontemplate
	}: {
		thread: WaThread;
		sending?: boolean;
		/** The template on its way now (its name), if one is: only its Send says "Sending…". */
		sendingTemplate?: string | null;
		/** Open with the box ready (or the template list, outside the window). */
		autofocus?: boolean;
		/** Inside the lead page's Activity box: no frame, and the box shows the 24-hour line. */
		bare?: boolean;
		onsend: (text: string) => Promise<boolean> | boolean;
		ontemplate: (name: string) => void;
	} = $props();

	let text = $state('');
	let asTemplate = $state(false);
	let box = $state<HTMLTextAreaElement>();

	const mode = $derived(composerMode(thread));

	// A template goes after 5 seconds, with Undo meanwhile (review 6.3): one click still sends, but
	// a wrong pick can be taken back. Leaving the page sends it at once (it was asked for).
	const HOLD_MS = 5000;
	let held = $state<{ name: string; label: string } | null>(null);
	let holdTimer: ReturnType<typeof setTimeout> | undefined;
	// The focus goes to Undo and a region that is always there says what happens (UX round 2, no. 8:
	// a status inserted already filled was not read, and the focus stayed on the list).
	let undoBtn = $state<HTMLButtonElement>();
	let said = $state('');
	// A second template picked while one is held: the held one goes now (it was asked for) and the
	// new one waits its 5 seconds, with its own Undo. Sends go one after the other (the page queues them).
	function pickTemplate(name: string) {
		if (held?.name === name) return;
		if (held) sendHeld();
		const t = thread.templates.find((x) => x.name === name);
		held = { name, label: t?.label ?? 'template' };
		said = `Sending “${held.label}” in 5 seconds. Undo stops it.`;
		holdTimer = setTimeout(sendHeld, HOLD_MS);
		void tick().then(() => undoBtn?.focus());
	}
	function sendHeld() {
		clearTimeout(holdTimer);
		const h = held;
		held = null;
		if (h) {
			said = `“${h.label}” sent.`;
			ontemplate(h.name);
		}
	}
	function undoHeld() {
		clearTimeout(holdTimer);
		const h = held;
		held = null;
		if (h) said = `“${h.label}” not sent.`;
	}
	onDestroy(() => {
		if (held) sendHeld();
	});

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

<div class="composer" class:bare data-testid="wa-composer">
	<!-- Mounted from the start, so a change is announced. -->
	<p class="sr" role="status" aria-live="polite" data-testid="wa-template-said">{said}</p>
	{#if mode === 'blocked'}
		<p class="muted note" role="status">{blockText(thread.send_block)}</p>
	{:else}
		{#if !bare}
			<p class="window" class:closed={mode === 'template'} data-testid="wa-window">{windowLine(thread.window, thread.messages.length > 0)}</p>
		{/if}
		{#if mode === 'text' && !asTemplate}
			<label class="sr" for="wa-text">Message</label>
			<textarea id="wa-text" class="input" rows="3" bind:this={box} bind:value={text} {onkeydown} placeholder="Write a message" aria-describedby="wa-keys" data-testid="wa-text"></textarea>
			<div class="foot">
				<span class="sr" id="wa-keys">Enter sends, Shift+Enter starts a new line.</span>
				<button type="button" class="btn text small other" onclick={() => (asTemplate = true)}>Send a template instead</button>
				<button type="button" class="btn" disabled={!canSubmit(text, sending, mode)} onclick={submit} data-testid="wa-send">
					{sending ? 'Sending…' : 'Send'}
				</button>
			</div>
		{:else}
			{#if held}
				<p class="held" data-testid="wa-template-held">
					Sending “{held.label}” in 5 seconds.
					<button type="button" class="btn quiet small" bind:this={undoBtn} onclick={undoHeld} data-testid="wa-template-undo">Undo</button>
					<button type="button" class="btn text small" onclick={sendHeld}>Send now</button>
				</p>
			{/if}
			<TemplatePicker templates={thread.templates} sending={[held?.name, sendingTemplate].filter((n): n is string => !!n)} onpick={pickTemplate} />
			{#if mode === 'text'}
				<div class="foot">
					<button type="button" class="btn text small other" onclick={() => (asTemplate = false)}>Write a message instead</button>
				</div>
			{/if}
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
	.composer.bare {
		padding: 0;
		border-top: 0;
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
	.held {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		color: var(--text-strong);
	}
	textarea {
		width: 100%;
		resize: vertical;
		min-height: 3rem;
	}
	/* The foot: the other way to write on the left, Send on the right. */
	.foot {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2) var(--space-3);
	}
	.other {
		margin-right: auto;
		padding-inline: 0;
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
</style>
