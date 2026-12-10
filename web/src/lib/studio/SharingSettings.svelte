<!--
	Two choices per project, for the Lead Artist and Admin: who shares review versions with the client (the artist
	or the Lead Artist) and whether sharing waits for QC by a colleague. Each is saved when it is chosen; if the
	server refuses, the old choice comes back and the reason is said. Final files always stay with the Lead Artist.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { settingsNote } from '$lib/review/share-rules';

	let {
		projectId,
		shareBy,
		qcRequired,
		archived = false,
		onsaved
	}: {
		projectId: string;
		shareBy: string;
		qcRequired: boolean;
		archived?: boolean;
		onsaved?: () => void;
	} = $props();

	const mutator = useMutator();
	// svelte-ignore state_referenced_locally
	let who = $state<'artist' | 'lead'>(shareBy === 'lead' ? 'lead' : 'artist');
	// svelte-ignore state_referenced_locally
	let req = $state(qcRequired);
	let message = $state('');
	let changes = $state('');

	async function save(next: { who: 'artist' | 'lead'; req: boolean }, back: { who: 'artist' | 'lead'; req: boolean }) {
		message = '';
		changes = '';
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `/api/projects/${projectId}/sharing`, { share_by: next.who, qc_required: next.req }), {
			invalidate: false,
			done: 'Saved'
		});
		if (result.status === 'ok') {
			changes = settingsNote(back, next);
			onsaved?.();
		}
		else {
			who = back.who;
			req = back.req;
			message = messageOf(result);
		}
	}
	function pickWho(v: 'artist' | 'lead') {
		const back = { who, req };
		who = v;
		void save({ who: v, req }, back);
	}
	function pickReq(v: boolean) {
		const back = { who, req };
		req = v;
		void save({ who, req: v }, back);
	}
</script>

<div class="settings" data-testid="sharing-settings">
	<fieldset disabled={archived || mutator.busy}>
		<legend>Who shares with the client</legend>
		<label class="opt">
			<input type="radio" name="share-by" checked={who === 'artist'} onchange={() => pickWho('artist')} data-testid="share-by-artist" />
			<span>The artist<small>Artists on this project share their own versions. The Lead Artist gets a quiet note. Default.</small></span>
		</label>
		<label class="opt">
			<input type="radio" name="share-by" checked={who === 'lead'} onchange={() => pickWho('lead')} data-testid="share-by-lead" />
			<span>The Lead Artist<small>The version waits on the Lead Artist's home until it is shared.</small></span>
		</label>
	</fieldset>
	<fieldset disabled={archived || mutator.busy}>
		<legend>QC by a colleague</legend>
		<label class="opt">
			<input type="radio" name="qc-required" checked={!req} onchange={() => pickReq(false)} data-testid="qc-optional" />
			<span>Optional<small>Artists may share without it. Default.</small></span>
		</label>
		<label class="opt">
			<input type="radio" name="qc-required" checked={req} onchange={() => pickReq(true)} data-testid="qc-needed" />
			<span>Required<small>Sharing waits for QC. The Lead Artist can share without it, with a reason that stays in the history.</small></span>
		</label>
	</fieldset>
	<p class="foot">Final files always stay with the Lead Artist. <a href="/help/sharing-and-qc">What this means</a></p>
	{#if changes}<p class="foot" role="status" data-testid="settings-note">{changes}</p>{/if}
	<FormMessage {message} />
</div>

<style>
	.settings {
		display: grid;
		gap: var(--space-5);
	}
	fieldset {
		margin: 0;
		padding: 0;
		border: 0;
	}
	legend {
		padding: 0 0 var(--space-2);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.opt {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		min-height: var(--hit);
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
		color: var(--text-strong);
		cursor: pointer;
	}
	input {
		flex: none;
		margin-top: 3px;
	}
	small {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.foot {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
