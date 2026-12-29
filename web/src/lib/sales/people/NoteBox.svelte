<script lang="ts">
	/** Add a note to the person's timeline. Saves, then clears; the page reloads its data. */
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { useUnsaved } from '$lib/ui/unsaved.svelte';
	import { PEOPLE_MESSAGES } from './messages';

	let { personId, bare = false }: {
		personId: string;
		/** Inside the Activity box (16 Dec): no heading of its own, Ctrl+Enter adds. */
		bare?: boolean;
	} = $props();
	const mutator = useMutator();
	let text = $state('');
	let error = $state('');
	/** In the Activity box the note is one line until it is first used (29 Dec). It stays open after
	 *  that, so nothing under it moves while the pointer is on its way there. */
	let used = $state(false);

	// Lane E hook-up (1.1): a typed note asks before a link, Back or a reload loses it, and is kept
	// for this browser tab while the person is away (the review drafts' prefix, so sign-out clears it).
	const draftKey = $derived(`xp:composer-draft:note:${personId}`);
	function readDraft(key: string): string {
		try {
			return sessionStorage.getItem(key) ?? '';
		} catch {
			return '';
		}
	}
	/** The text came back from the tab's storage and was never saved: the box says so. */
	let restored = $state(false);
	$effect.pre(() => {
		// From the stored value, not `text`: reading that here would run this on every keystroke.
		const kept = readDraft(draftKey);
		text = kept;
		restored = kept.trim() !== '';
		used = false;
		error = '';
	});
	const resting = $derived(bare && !used && text.trim() === '' && error === '');
	function keep() {
		if (!text.trim()) restored = false;
		try {
			if (text.trim()) sessionStorage.setItem(draftKey, text);
			else sessionStorage.removeItem(draftKey);
		} catch {
			// Storage refused: the question before leaving still protects it.
		}
	}
	function discard() {
		text = '';
		error = '';
		keep();
	}
	useUnsaved(() => text.trim() !== '' && !mutator.busy, 'Your note is not saved yet.');

	async function add(e?: SubmitEvent) {
		e?.preventDefault();
		error = '';
		const body = text.trim();
		if (!body) {
			error = PEOPLE_MESSAGES.empty_note;
			return;
		}
		const id = personId;
		const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/people/${id}/notes`, { text: body }), {
			done: 'Note added',
			messages: PEOPLE_MESSAGES,
			onOk: () => {
				// Moved to another lead meanwhile: its box and draft are left alone.
				if (personId !== id) return sessionStorage.removeItem(`xp:composer-draft:note:${id}`);
				text = '';
				keep();
			}
		});
		if (r.status === 'error') error = r.message;
	}
</script>

<form class="note" class:bare class:resting onsubmit={add} onfocusin={() => (used = true)}>
	<label for="note-text" class="label" class:sr-only={bare}>Add a note</label>
	<textarea
		id="note-text"
		class="input"
		rows={resting ? 1 : 3}
		bind:value={text}
		oninput={keep}
		onkeydown={(e) => {
			if (bare && e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
				e.preventDefault();
				void add();
			}
		}}
		maxlength="4000"
		placeholder={bare ? 'Write a note…' : undefined}
		aria-describedby={bare ? 'note-keys' : undefined}
		data-testid="note-text"
		class:draft={restored}
	></textarea>
	{#if restored}
		<div class="unsaved" role="status" data-testid="note-unsaved">
			<span>Not saved yet</span>
			<button type="button" class="btn quiet small" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => add()} data-testid="note-unsaved-save">Save</button>
			<button type="button" class="btn text small" onclick={discard} data-testid="note-unsaved-discard">Discard</button>
		</div>
	{/if}
	{#if error}<FormMessage message={error} />{/if}
	<!-- The box's one foot (owner, 17 Dec): help on the left, the main button on the right; grey
	     until there is a note to add, like WhatsApp's and the email's Send. -->
	<div class="foot">
		{#if bare}<span class="keys" id="note-keys">Ctrl+Enter adds it</span>{/if}
		<button type="submit" class="btn" disabled={!text.trim()} aria-disabled={mutator.busy ? 'true' : undefined} data-testid="note-add">Add note</button>
	</div>
</form>

<style>
	.note {
		display: grid;
		gap: var(--space-2);
		margin-bottom: var(--space-6);
		max-width: 44rem;
	}
	.label {
		font: var(--t-label);
		color: var(--text-strong);
	}
	textarea {
		width: 100%;
		resize: vertical;
	}
	/* Unlike anything in Activity: a dashed warning edge round text that is not saved. */
	textarea.draft {
		border: 1px dashed var(--warning);
	}
	.unsaved {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		font: var(--t-label);
		color: var(--warning);
	}
	.note.bare {
		margin: 0;
		max-width: none;
	}
	.note.resting textarea {
		height: var(--hit);
		resize: none;
	}
	.note.resting .foot {
		display: none;
	}
	.foot {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2) var(--space-3);
	}
	.keys {
		margin-right: auto;
		font: var(--t-tiny);
		color: var(--text-2);
	}
	/* A phone has no Ctrl key. */
	@media (max-width: 767px), (pointer: coarse) {
		.keys {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
	}
</style>
