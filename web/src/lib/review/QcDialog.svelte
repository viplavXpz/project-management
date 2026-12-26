<!--
	Send for QC: choose a colleague to check a draft before the client gets it, and say what to look at if
	you like. Only the studio ever reads any of it. The list is `GET …/colleagues?for=qc&version=` (the
	creator and everyone who uploaded to the draft are left out by the server); the person who checked last
	starts chosen. What was typed stays when the server refuses.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import PersonPicker from '$lib/work/PersonPicker.svelte';
	import { firstWord, toPickPeople, todayIst, type Colleague, type PickPerson } from '$lib/work/pass-on-rules';
	import { QC_MESSAGES } from './qc-rules';

	let {
		open = $bindable(false),
		projectId,
		versionId,
		about,
		onasked
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		/** "Film, Draft 2 of Orrin One film". */
		about: string;
		/** After the request was made: the page reads the version again. */
		onasked: () => void;
	} = $props();

	const mutator = useMutator();
	const MAX_LOOK = 300;
	let colleagues = $state<Colleague[] | null>(null);
	let failed = $state(false);
	let chosen = $state('');
	let look = $state('');
	let message = $state('');
	let asked = 0;

	const people = $derived<PickPerson[]>(colleagues ? toPickPeople(colleagues, todayIst()) : []);
	const chosenName = $derived(people.find((p) => p.id === chosen)?.name ?? '');

	$effect(() => {
		if (!open) return;
		untrack(() => {
			chosen = '';
			look = '';
			message = '';
			failed = false;
			colleagues = null;
			const seq = ++asked;
			void api(fetch, `/api/projects/${encodeURIComponent(projectId)}/colleagues?for=qc&version=${encodeURIComponent(versionId)}`)
				.then(async (res) => {
					if (!res.ok) throw new Error('no');
					const list = (await res.json()) as Colleague[];
					if (seq !== asked) return;
					colleagues = list;
					chosen = list.find((c) => c.checked_last)?.user_id ?? '';
				})
				.catch(() => {
					if (seq === asked) failed = true;
				});
		});
	});

	async function submit() {
		if (mutator.busy) return;
		if (!chosen) {
			message = 'Choose who should check it.';
			return;
		}
		message = '';
		const who = chosenName;
		const text = look.trim();
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `/api/projects/${encodeURIComponent(projectId)}/versions/${encodeURIComponent(versionId)}/qc`, {
					checker: chosen,
					...(text ? { look_at: text } : {})
				}),
			{ invalidate: false, messages: QC_MESSAGES, done: `Sent to ${who}` }
		);
		if (result.status === 'ok') {
			open = false;
			onasked();
		} else if (result.status === 'error') message = messageOf(result);
	}
</script>

<Dialog bind:open title="Send for QC" description={about} size="md" class="qc-dialog">
	<div class="body">
		{#if failed}
			<p role="alert">We could not load your colleagues. Close this and try again.</p>
		{:else if !colleagues}
			<p role="status">Loading colleagues</p>
		{:else}
			<PersonPicker {people} bind:value={chosen} id="qc-{versionId}" emptyText="There is no colleague who can check this right now." />
		{/if}
		<div class="why">
			<label for="qc-look-{versionId}">What to look at, if you like</label>
			<textarea
				id="qc-look-{versionId}"
				class="input"
				rows="4"
				maxlength={MAX_LOOK}
				placeholder="The logo size, and the last second"
				bind:value={look}
			></textarea>
			<p>Only the studio sees this.</p>
		</div>
		<FormMessage {message} />
	</div>
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		<button type="button" class="btn" data-testid="qc-submit" aria-disabled={mutator.busy || !chosen ? 'true' : undefined} onclick={submit}>
			{chosenName ? `Send to ${firstWord(chosenName)}` : 'Send for QC'}
		</button>
	</div>
</Dialog>

<style>
	.body {
		display: grid;
		gap: var(--space-4);
	}
	.body p,
	.why label {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.why {
		display: grid;
		gap: var(--space-2);
	}
	/* The box grows with what is written, from three lines to seven, so a two-sentence note is read
	   whole on a phone, never scrolled with its first line cut at the edge (round 6, ui 10). Where
	   the browser cannot grow it, four rows. */
	.why textarea {
		field-sizing: content;
		min-height: calc(3lh + 2 * var(--space-2) + 2px);
		max-height: calc(7lh + 2 * var(--space-2) + 2px);
		resize: none;
	}
	/* A person's detail ("Artist (limited), on this project, free this week") breaks into even lines,
	   never one with an orphan word (round 5, ui S9). */
	.body :global([data-testid='person-picker'] .detail) {
		text-wrap: balance;
	}
</style>
