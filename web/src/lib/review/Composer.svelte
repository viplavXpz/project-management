<!--
	The comment composer: the body (a counter from 3 500 characters), what is marked, and the
	save button whose words say what happens: "Save draft" (client: only their team sees it),
	"Add comment" (studio, internal), "Log for the client" (the studio's Log mode, D38). On video it
	also sets an in–out range (I and O, or the buttons) at the current frame.

	Typed text is never discarded silently (QA-1): Escape, the Close button and a click outside
	only hide the composer, and the page keeps the text (`onbody`) as an unsaved local draft that
	comes back, prefilled, the next time the composer opens (`restored`). Only the explicit
	"Discard" button (or a successful save) clears it.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { SESSION_ENDED } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { MAX_BODY, COUNTER_FROM } from './composer-rules';

	let {
		mode,
		summary,
		video = false,
		frame = 0,
		range = $bindable(null),
		busy = false,
		error = '',
		initial = '',
		restored = false,
		onsave,
		onbody,
		onhide,
		oncancel
	}: {
		mode: 'draft' | 'studio' | 'log';
		/** What is marked ("Point · frame 121 · 00:00:05:00"). */
		summary: string;
		video?: boolean;
		/** The shown frame, for In / Out. */
		frame?: number;
		range?: [number, number] | null;
		busy?: boolean;
		error?: string;
		initial?: string;
		/** `initial` is unsaved text from an earlier, hidden composer: say so. */
		restored?: boolean;
		onsave: (body: string) => void;
		/** Every change of the text, so the page can keep it if the composer is hidden. */
		onbody?: (body: string) => void;
		/** Escape: hide the composer, keeping the text. */
		onhide?: () => void;
		/** Discard: close and forget the text. */
		oncancel: () => void;
	} = $props();

	let body = $state(untrack(() => initial));
	let textarea: HTMLTextAreaElement | undefined = $state();
	const length = $derived(body.trim().length);
	const label = $derived(mode === 'draft' ? 'Save draft' : mode === 'log' ? 'Log for the client' : 'Add comment');
	const hint = $derived(
		mode === 'draft'
			? 'Only your team sees drafts until they are sent to the studio.'
			: mode === 'log'
				? 'Feedback the client gave outside the portal. The client sees it once you record the round.'
				: 'Studio comments are internal: the client never sees them.'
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
		if (busy || length === 0 || length > MAX_BODY) return;
		onsave(body);
	}
</script>

<form class="composer" onsubmit={submit} data-testid="composer" aria-label="New comment">
	<p class="summary" data-testid="composer-summary">{summary}</p>
	{#if restored && body.trim() !== ''}
		<p class="muted hint" role="status" data-testid="composer-restored">Your unsaved text from before is back. Discard it if you do not want it.</p>
	{/if}
	<label class="sr-only" for="composer-body">Comment</label>
	<textarea
		id="composer-body"
		class="field"
		bind:this={textarea}
		bind:value={body}
		rows="4"
		maxlength={MAX_BODY + 200}
		placeholder="What should change?"
		aria-describedby="composer-hint"
		onkeydown={(e) => {
			if (e.key === 'Escape') {
				e.stopPropagation();
				(onhide ?? oncancel)();
			}
		}}
	></textarea>
	{#if length >= COUNTER_FROM}
		<p class="counter" class:over={length > MAX_BODY} aria-live="polite">{length} / {MAX_BODY}</p>
	{/if}
	{#if video}
		<div class="range">
			<button type="button" class="btn secondary small" onclick={setIn}>Set in<span class="sr-only"> at this frame</span> (I)</button>
			<button type="button" class="btn secondary small" onclick={setOut}>Set out<span class="sr-only"> at this frame</span> (O)</button>
			{#if range}
				<button type="button" class="btn secondary small" onclick={() => (range = null)}>Clear range</button>
			{/if}
		</div>
	{/if}
	<p id="composer-hint" class="muted hint">{hint}</p>
	{#if error}
		<FormMessage message={error} />
		{#if error === SESSION_ENDED}
			<p class="muted hint" data-testid="composer-kept">Your text is kept: it will be here when you come back.</p>
		{/if}
	{/if}
	<div class="actions">
		<button type="submit" class="btn" aria-disabled={busy || length === 0 || length > MAX_BODY ? 'true' : undefined} data-testid="composer-save">
			{label}
		</button>
		<button type="button" class="btn secondary" onclick={oncancel} data-testid="composer-discard">
			{length > 0 ? 'Discard' : 'Cancel'}
		</button>
	</div>
</form>

<style>
	.composer {
		display: grid;
		gap: var(--space-2);
		min-width: min(22rem, 80vw);
	}
	.summary {
		margin: 0;
		font-weight: 600;
		color: var(--text-strong);
	}
	textarea {
		width: 100%;
		resize: vertical;
	}
	.counter {
		margin: 0;
		font-size: 0.85rem;
		color: var(--text-2);
		text-align: right;
	}
	.counter.over {
		color: var(--danger);
	}
	.range,
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.btn.small {
		min-height: 44px;
	}
	.hint {
		margin: 0;
		font-size: 0.85rem;
	}
</style>
