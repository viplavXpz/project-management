<!--
	The comment box: what it is about ("Hero film, at 0:06"), the words, and one button "Add". On video
	"Make it a stretch of time" opens the in and out (I and O, or the buttons) at the shown frame; on a
	phone "Make it an area" lets one finger draw on the picture. The frame itself is stored exactly.

	Typed text is never discarded silently (QA-1): Escape, the Close button and a click outside only
	hide the box, and the page keeps the text (`onbody`) as an unsaved local draft that comes back,
	prefilled, the next time (`restored`). Only "Discard" (or a successful save) clears it.

	The studio writes internal notes, and with `mayLog` picks "The client said this": the words are then
	the client's feedback, kept until they are recorded (D38).
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { SESSION_ENDED } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import { MAX_BODY, COUNTER_FROM } from './composer-rules';

	let {
		mode,
		title,
		where,
		cost = '',
		placeholder = '',
		video = false,
		frame = 0,
		range = $bindable(null),
		area = $bindable(false),
		mayArea = false,
		mayLog = false,
		onmode,
		busy = false,
		error = '',
		initial = '',
		restored = false,
		optional = false,
		saveLabel = 'Add',
		onsave,
		onbody,
		onhide,
		oncancel
	}: {
		mode: 'draft' | 'studio' | 'log';
		/** Says what is asked when it is not a new comment ("What is still missing?"). */
		title?: string;
		/** What it is about: "Hero film, at 0:06". */
		where: string;
		/** What adding costs after a send: "Joins round 1", "Uses round 2 of 3". */
		cost?: string;
		placeholder?: string;
		video?: boolean;
		/** The shown frame, for In and Out. */
		frame?: number;
		range?: [number, number] | null;
		/** One finger draws the area on the picture. */
		area?: boolean;
		mayArea?: boolean;
		/** Studio: the words can be the client's. */
		mayLog?: boolean;
		onmode?: (log: boolean) => void;
		busy?: boolean;
		error?: string;
		initial?: string;
		/** `initial` is unsaved text from before. */
		restored?: boolean;
		/** The text may stay empty ("Not yet" without words). */
		optional?: boolean;
		saveLabel?: string;
		onsave: (body: string) => void;
		/** Every change of the text, so the page can keep it when the box is hidden. */
		onbody?: (body: string) => void;
		/** Escape: hide the box, keeping the text. */
		onhide?: () => void;
		/** Discard: close and forget the text. */
		oncancel: () => void;
	} = $props();

	let body = $state(untrack(() => initial));
	let textarea: HTMLTextAreaElement | undefined = $state();
	let stretch = $state(false);
	let missing = $state(false);
	const length = $derived(body.trim().length);
	const problem = $derived(
		error === NETWORK_ERROR ? 'Not saved. Your text is kept on this device. Try again.' : error
	);

	$effect(() => {
		textarea?.focus();
	});
	$effect(() => {
		onbody?.(body);
	});

	function setIn() {
		const out = range ? Math.max(range[1], frame) : frame;
		range = [frame, out];
	}
	function setOut() {
		const start = range ? Math.min(range[0], frame) : frame;
		range = [start, Math.max(start, frame)];
	}

	function submit(e: SubmitEvent) {
		e.preventDefault();
		if (busy || length > MAX_BODY) return;
		if (length === 0 && !optional) {
			missing = true;
			textarea?.focus();
			return;
		}
		onsave(body);
	}
</script>

<form class="composer" onsubmit={submit} data-testid="composer" aria-label={title ?? 'New comment'}>
	{#if title}<p class="title">{title}</p>{/if}
	<p class="where" data-testid="composer-summary">{where}</p>
	{#if mayLog}
		<div class="from" role="radiogroup" aria-label="Whose words" data-testid="log-toggle">
			<label><input type="radio" name="whose" checked={mode !== 'log'} onchange={() => onmode?.(false)} /> Team note</label>
			<label><input type="radio" name="whose" checked={mode === 'log'} onchange={() => onmode?.(true)} /> The client said this</label>
		</div>
	{/if}
	{#if restored && body.trim() !== ''}
		<p class="hint" role="status" data-testid="composer-restored">Your text from before.</p>
	{/if}
	<label class="sr-only" for="composer-body">Comment</label>
	<textarea
		id="composer-body"
		class="input"
		bind:this={textarea}
		bind:value={body}
		rows="3"
		maxlength={MAX_BODY + 200}
		{placeholder}
		aria-invalid={missing && length === 0 ? 'true' : undefined}
		aria-describedby="composer-hint"
		oninput={() => (missing = false)}
		onkeydown={(e) => {
			if (e.key === 'Escape') {
				e.stopPropagation();
				(onhide ?? oncancel)();
			} else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
				e.preventDefault();
				(e.currentTarget as HTMLTextAreaElement).form?.requestSubmit();
			}
		}}
	></textarea>
	{#if length >= COUNTER_FROM}
		<p class="counter" class:over={length > MAX_BODY} aria-live="polite">{length} / {MAX_BODY}</p>
	{/if}
	{#if missing && length === 0}<p class="error-text hint" role="alert">Write something first.</p>{/if}
	{#if video && (stretch || range)}
		<div class="row">
			<button type="button" class="btn quiet" onclick={setIn}>Set start<span class="sr-only"> at this frame</span></button>
			<button type="button" class="btn quiet" onclick={setOut}>Set end<span class="sr-only"> at this frame</span></button>
			<button type="button" class="btn text" onclick={() => ((range = null), (stretch = false))}>One frame</button>
		</div>
	{:else if video}
		<button type="button" class="btn text start" onclick={() => ((stretch = true), setIn())}>Make it a stretch of time</button>
	{/if}
	{#if mayArea}
		<button type="button" class="btn text start" aria-pressed={area} data-testid="make-area" onclick={() => (area = !area)}>
			{area ? 'Draw it on the picture' : 'Make it an area'}
		</button>
	{/if}
	<p id="composer-hint" class="hint">
		{mode === 'log'
			? 'The client sees it once it is recorded.'
			: mode === 'studio'
				? 'The client never sees it.'
				: cost
					? `${cost}. Not sent yet.`
					: 'Your team sees it. The studio sees it when it is sent.'}
	</p>
	{#if problem}
		<FormMessage message={problem} />
		{#if error === SESSION_ENDED}
			<p class="hint" data-testid="composer-kept">Your text is kept: it will be here when you come back.</p>
		{/if}
	{/if}
	<div class="row end">
		<button type="button" class="btn quiet" onclick={oncancel} data-testid="composer-discard">{length > 0 ? 'Discard' : 'Cancel'}</button>
		<button type="submit" class="btn" aria-disabled={busy || length > MAX_BODY ? 'true' : undefined} data-testid="composer-save">
			{busy ? 'Adding' : optional && length === 0 ? 'Next without words' : saveLabel}
		</button>
	</div>
</form>

<style>
	.composer {
		display: grid;
		gap: var(--space-2);
		min-width: min(19rem, 80vw);
	}
	.title {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.where,
	.hint,
	.counter {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.counter {
		text-align: right;
	}
	.over,
	.error-text {
		color: var(--danger);
	}
	textarea {
		resize: vertical;
	}
	.from {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-4);
	}
	.from label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		color: var(--text-strong);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.end {
		justify-content: flex-end;
	}
	.start {
		justify-self: start;
		padding-left: 0;
	}
</style>
