<!--
	The studio's one line to the client. It shows on the client's project page (and is the sentence
	beside "Running late"; as the reason a step is late it can carry the date the studio now expects
	it, which the client reads as "We now expect it by Thu 17 Dec", UX review 11.2). "Also send" is off by default and after every save, and only offered when sending
	is switched on and somebody at the client has a login.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import type { ContactView, StudioProject } from '$lib/project/types';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import { istToday } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf, NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import { guardedClose } from './guarded-close.svelte';

	let { project, late = false, onclose }: {
		/** Whose note; null is closed. */
		project: { id: string; name: string } | null;
		/** It explains a late date: starts empty and says that an old note is replaced. */
		late?: boolean;
		onclose: () => void;
	} = $props();

	const MAX = 200;
	const mutator = createMutator();
	/** The note the client sees now; null while loading. */
	let saved = $state<string | null>(null);
	let body = $state('');
	let contact = $state<ContactView | null>(null);
	let send = $state(false);
	/** Late only: the day the studio now expects the step by (optional). */
	let expected = $state('');
	let message = $state('');
	const canSend = $derived(!!contact?.note_sending && (contact?.client_logins ?? 0) > 0);

	async function load(id: string) {
		saved = null;
		body = '';
		send = false;
		expected = '';
		message = '';
		try {
			const [p, c] = await Promise.all([api(fetch, `/api/projects/${id}`), api(fetch, `/api/projects/${id}/contact`)]);
			if (!p.ok) throw new Error();
			saved = ((await p.json()) as StudioProject).studio_note?.body ?? '';
			contact = c.ok ? ((await c.json()) as ContactView) : null;
			if (!late) body = saved;
		} catch {
			message = NETWORK_ERROR;
		}
	}
	$effect(() => {
		const id = project?.id;
		if (id) untrack(() => void load(id));
	});

	async function save(text: string) {
		if (!project || mutator.busy || saved === null) return;
		message = '';
		const sends = canSend && send && text !== '';
		const payload: { body: string; send_to_client?: boolean; expected_on?: string } = { body: text };
		if (sends) payload.send_to_client = true;
		if (late && expected && text) payload.expected_on = expected;
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', `/api/projects/${project.id}/note`, payload),
			{ done: sends ? 'Saved. It is sent to the client too.' : text ? 'Note saved.' : 'Note cleared.' }
		);
		if (result.status === 'ok') onclose();
		else message = messageOf(result);
	}

	const guard = guardedClose({
		open: () => project !== null,
		busy: () => mutator.busy,
		dirty: () => saved !== null && ((body.trim() !== '' && body.trim() !== saved) || expected !== ''),
		close: () => onclose()
	});
</script>

<svelte:window onkeydowncapture={guard.escape} />

<Dialog open={project !== null} title={late ? 'Why is it late?' : 'Note to the client'} class="note-dialog" dismissible={false}>
	{#if project}
		<form
			onsubmit={(e) => {
				e.preventDefault();
				if (late && !body.trim()) message = 'Write one sentence the client can read.';
				else void save(body.trim());
			}}
			oninput={() => (message = '')}
			novalidate
		>
			<label for="note">One line the client sees on {project.name}</label>
			<input id="note" class="input" type="text" maxlength={MAX} bind:value={body} disabled={saved === null} />
			{#if late && saved}<p class="small">It replaces the note there now: “{saved}”</p>{/if}
			{#if late}
				<span class="label" id="expected-l">When do you now expect it? <span class="optional">(optional)</span></span>
				<DatePicker bind:value={expected} label="Expected new date" min={istToday()} today={istToday()} placeholder="Pick a date" testid="note-expected" />
				<p class="small">The client reads: “We now expect it by …”. Leave it empty if you don't know yet.</p>
			{/if}
			{#if body.length >= MAX * 0.8}<p class="small" aria-live="polite">{body.length} of {MAX} characters</p>{/if}
			{#if canSend}
				<label class="send">
					<input type="checkbox" bind:checked={send} data-testid="note-send" />
					<span>Also send to the client<br /><span class="small">They get it by WhatsApp or email.</span></span>
				</label>
			{/if}
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={guard.cancel}>Cancel</button>
				{#if saved && !late}
					<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => save('')}>Clear</button>
				{/if}
				<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>Save note</button>
			</div>
		</form>
	{/if}
</Dialog>

<style>
	form {
		display: grid;
		gap: var(--space-2);
	}
	label[for='note'],
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.optional {
		font-weight: 400;
	}
	.small {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.send {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		min-height: var(--hit);
		padding-top: var(--space-2);
		color: var(--text-strong);
	}
</style>
