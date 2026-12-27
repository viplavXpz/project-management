<!--
	Pass on: give one comment or several to a colleague, with a reason if you like (the studio
	reads it, a client never does). Used from My work and from the card in the review room. The
	toast offers Undo for 30 seconds: the same call back to the first person. What was typed stays
	when the server refuses, so a refusal never costs the reason.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { scrollHintY } from '$lib/ui/scroll-hint';
	import PersonPicker from './PersonPicker.svelte';
	import {
		firstWord,
		passedOnLine,
		PASS_ON_MESSAGES,
		toPickPeople,
		todayIst,
		type Colleague,
		type PickPerson
	} from './pass-on-rules';

	let {
		open = $bindable(false),
		projectId,
		commentIds,
		about,
		undoTo,
		onchanged
	}: {
		open?: boolean;
		projectId: string;
		commentIds: string[];
		/** What is passed on, in words: the comment, or "3 comments on Orrin One film". */
		about: string;
		/** Whoever has them when the dialog opens: not listed, and where Undo sends them back. */
		undoTo: string;
		/** After the hand-over or its undo: the page loads its data again. */
		onchanged: () => void;
	} = $props();

	const mutator = useMutator();
	const MAX_REASON = 300;
	let colleagues = $state<Colleague[] | null>(null);
	let failed = $state(false);
	let chosen = $state('');
	let reason = $state('');
	let message = $state('');
	// Focus opens on choosing a person (the search, else the first person), never on the optional
	// Reason box, which raised a phone's keyboard first (UI audit 24 Dec, no. 32). While the list is
	// still loading it waits on Cancel, and moves to the list once it is there.
	let peopleBox = $state<HTMLElement | null>(null);
	function firstPick(): HTMLElement | null {
		return peopleBox?.querySelector<HTMLElement>('input[type="search"], button.pick') ?? null;
	}
	function startFocus(): HTMLElement | null {
		return firstPick() ?? document.querySelector<HTMLElement>('.pass-on .ui-dialog__actions .btn.quiet');
	}
	$effect(() => {
		const box = peopleBox;
		if (!open || !box) return;
		const waiting = document.activeElement?.closest('.pass-on .ui-dialog__actions');
		if (waiting) firstPick()?.focus();
	});
	// Each opening asks again (who is free changes); an answer from an earlier opening is dropped.
	let asked = 0;

	const people = $derived<PickPerson[]>(
		colleagues ? toPickPeople(colleagues.filter((c) => c.user_id !== undoTo), todayIst()) : []
	);
	const chosenName = $derived(people.find((p) => p.id === chosen)?.name ?? '');

	$effect(() => {
		if (!open) return;
		untrack(() => {
			chosen = '';
			reason = '';
			message = '';
			failed = false;
			colleagues = null;
			const key = projectId;
			const seq = ++asked;
			void api(fetch, `/api/projects/${encodeURIComponent(key)}/colleagues?for=hand_over`)
				.then(async (res) => {
					if (!res.ok) throw new Error('no');
					const list = (await res.json()) as Colleague[];
					if (seq === asked) colleagues = list;
				})
				.catch(() => {
					if (seq === asked) failed = true;
				});
		});
	});

	const call = (ids: string[], to: string, why?: string) => () =>
		sendJson(fetch, 'POST', `/api/projects/${encodeURIComponent(projectId)}/hand-over`, {
			comment_ids: ids,
			to,
			...(why ? { reason: why } : {})
		});

	async function submit() {
		if (mutator.busy) return;
		if (!chosen) {
			message = 'Choose who to pass it on to.';
			return;
		}
		message = '';
		const to = chosen;
		// The toast outlives this dialog, and the page may open it for other comments meanwhile: Undo takes back these.
		const ids = [...commentIds];
		const back = undoTo;
		const why = reason.trim();
		const result = await mutator.run(call(ids, to, why || undefined), {
			invalidate: false,
			messages: PASS_ON_MESSAGES,
			done: passedOnLine(ids.length, chosenName),
			// The server takes it back for 30 seconds.
			toastMs: 30_000,
			undo: async () => {
				const res = await call(ids, back)();
				if (res.ok) onchanged();
				return res;
			}
		});
		if (result.status === 'ok') {
			open = false;
			onchanged();
		} else if (result.status === 'error') {
			message = messageOf(result);
		}
	}
</script>

<Dialog bind:open title="Pass on" description={about} size="md" class="pass-on" initialFocus={startFocus}>
	<div class="body">
		{#if failed}
			<p role="alert">We could not load your colleagues. Close this and try again.</p>
		{:else if !colleagues}
			<p role="status">Loading colleagues</p>
		{:else}
			<!-- The list scrolls on its own, so the Reason box stays in view above the buttons (3.7). -->
			<!-- A cut edge fades (scrollHintY marks it), so a person half out of sight reads as more below. -->
			<div class="people" bind:this={peopleBox} use:scrollHintY>
				<PersonPicker {people} bind:value={chosen} id="pass-on-{commentIds[0]}" emptyText="There is nobody to pass this on to right now." />
			</div>
		{/if}
		<div class="why">
			<label for="pass-on-why-{commentIds[0]}">Reason, if you like</label>
			<textarea
				id="pass-on-why-{commentIds[0]}"
				class="input"
				rows="2"
				maxlength={MAX_REASON}
				placeholder="Booked on Halden until Friday"
				bind:value={reason}
			></textarea>
		</div>
		<FormMessage {message} />
	</div>
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		<button type="button" class="btn" data-testid="pass-on-submit" aria-disabled={mutator.busy ? 'true' : undefined} onclick={submit}>
			{chosenName ? `Pass on to ${firstWord(chosenName)}` : 'Pass on'}
		</button>
	</div>
</Dialog>

<style>
	.body {
		display: grid;
		gap: var(--space-4);
	}
	.body p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* Inner room so the search box's focus ring isn't sliced by the scroll box (it clips x too). */
	.people {
		max-height: min(40vh, 22rem);
		padding: var(--space-1);
		margin: calc(-1 * var(--space-1));
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.people:global([data-more-bottom]) {
		mask-image: linear-gradient(to bottom, #000 calc(100% - 40px), transparent);
	}
	.people:global([data-more-top]) {
		mask-image: linear-gradient(to top, #000 calc(100% - 40px), transparent);
	}
	.people:global([data-more-top][data-more-bottom]) {
		mask-image: linear-gradient(to bottom, transparent, #000 40px, #000 calc(100% - 40px), transparent);
	}
	.why {
		display: grid;
		gap: var(--space-2);
	}
	.why label {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
