<!--
	The actions on one studio version: Share with the client (the review room's dialog), Take back
	(confirmed), the version's watermark, and Delete for versions never shown to the client. Only actions the API would allow are offered (`versionActions`); Share stays
	visible but inactive while it is blocked, with the reason as text next to it.
-->
<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { clientNotified, loadReach, loadSending, type Reach, type Sending } from '$lib/notify/sending';
	import type { VersionStudio, WatermarkMode } from '$lib/media/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator, type MutateResult } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { uploadActivity } from '$lib/upload/activity.svelte';
	import ShareDialog from '$lib/review/ShareDialog.svelte';
	import QcDialog from '$lib/review/QcDialog.svelte';
	import { draftButtons, qcStatus, QC_MESSAGES, WITHDRAWN } from '$lib/review/qc-rules';
	import { answersBy, endedWords, goingText, stillTrue, UNDO_MESSAGES } from '$lib/review/share-rules';
	import { shareClock } from '$lib/review/share-clock.svelte';
	import { stopUploads } from './stop-uploads';
	import { listTitle, uploaderNames, type VersionActions } from './versions';

	let {
		projectId,
		version,
		actions,
		projectWatermark,
		milestoneName,
		company,
		sharing = null,
		holdsShare = false,
		internal = false,
		me = ''
	}: {
		projectId: string;
		version: VersionStudio;
		milestoneName: string;
		/** The client company: "Share Hero film with Kestrel?" */
		company: string;
		actions: VersionActions;
		/** The project's watermark switch (what `inherit` follows), when known. */
		projectWatermark: boolean | null;
		/** The project's QC and sharing settings, once known: then the draft's buttons follow `draftButtons`. */
		sharing?: { qcRequired: boolean; shareBy: 'artist' | 'lead' } | null;
		/** The caller holds `version.share` (also where nothing is shared, on an internal milestone). */
		holdsShare?: boolean;
		/** The milestone is internal: its versions are never shared. */
		internal?: boolean;
		/** The caller's name, as the check names whoever asked. */
		me?: string;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const uid = $derived(`share-${version.id}`);
	const base = $derived(`/api/projects/${projectId}/versions/${version.id}`);
	let message = $state('');
	let shareTried = $state(false);
	// A draft is not offered for sharing before every file of it has arrived (critique M2).
	const arriving = $derived(uploadActivity.get(version.id));
	const blocked = $derived(arriving ? `${arriving.label}. Share once every file has arrived.` : actions.shareBlocked);

	/** Refusals that mean the page is out of date: show them, then load what is true now. */
	const STALE = new Set([
		'not_shared',
		'version_shared',
		'version_frozen',
		'review_approved',
		'client_reviewing',
		'logged_feedback_pending'
	]);
	/** Plan 4 D19/D24: what the share and unshare refusals mean here. */
	const SHARE_TEXT: Record<string, string> = {
		review_approved:
			'The client approved this review. Reopen the review on the project page before sharing another version.',
		client_reviewing: 'The client has started reviewing this version, so it stays with them.',
		logged_feedback_pending: 'Record or discard the feedback logged on this version first, then take it back.'
	};
	async function settle(result: MutateResult, confirmed: boolean) {
		message =
			result.status === 'error' && result.code && SHARE_TEXT[result.code]
				? SHARE_TEXT[result.code]
				: messageOf(result, { confirmed });
		if (result.status === 'error' && result.code && STALE.has(result.code)) {
			await invalidate('app:versions').catch(() => {});
		}
	}

	// QC: a draft not yet with the client shows where its check stands and offers Send for QC / Withdraw;
	// one main button at a time, chosen by `draftButtons`.
	let qcOpen = $state(false);
	const draft = $derived(
		sharing && version.kind === 'review' && version.visibility !== 'shared'
			? draftButtons({
					qc: version.qc?.state ?? null,
					qcRequired: sharing.qcRequired,
					shareBy: sharing.shareBy,
					role: holdsShare ? 'lead' : 'artist',
					mayUpload: actions.edit,
					mayShare: version.may_share,
					mayAsk: version.may_ask_qc,
					askedByMe: !!version.qc && version.qc.asked_by === me,
					everShared: version.ever_shared,
					internal,
					shared: version.share_pending ? 'waiting' : 'no',
					mayUndo: !!version.share_pending && (version.share_pending.asked_by_me || holdsShare)
				})
			: null
	);
	const has = (key: string) => !draft || draft.main?.key === key || draft.others.some((o) => o.key === key);
	const isMain = (key?: string) => !!key && draft?.main?.key === key;
	const shareBtn = $derived(draft ? ([draft.main, ...draft.others].find((b) => b?.key === 'share' || b?.key === 'share_without') ?? null) : null);
	const status = $derived(draft ? qcStatus(version.qc) : null);
	const clock = shareClock();
	const waitText = $derived(version.share_pending ? goingText(version.share_pending.due_at, clock.now, company, version.share_pending.asked_by_me) : '');
	// What became of a share that waited, in the room's words.
	let ended = $state('');
	let last: { due: string; mine: boolean } | null = null;
	$effect(() => {
		const p = version.share_pending;
		const said = endedWords({ wasWaiting: !!last, waiting: !!p, shared: version.visibility === 'shared', due: last?.due ?? '', now: clock.now, mine: !!last?.mine });
		ended = said || untrack(() => stillTrue(ended, version.visibility === 'shared'));
		last = p ? { due: p.due_at, mine: p.asked_by_me } : null;
	});
	// Due: the server carries it out within seconds; read the list again until it has.
	$effect(() => {
		const due = version.share_pending?.due_at;
		if (!due || clock.now < Date.parse(due)) return;
		const id = setInterval(() => void invalidate('app:versions').catch(() => {}), 4000);
		return () => clearInterval(id);
	});
	let statusLine: HTMLElement | undefined = $state();
	async function focusStatus() {
		await tick();
		statusLine?.focus();
	}
	async function undoShare() {
		message = '';
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `${base}/share`), {
			messages: UNDO_MESSAGES,
			done: 'Not shared. The client saw nothing.'
		});
		await settle(result, false);
		// The toast said it already.
		if (result.status === 'ok') ended = '';
		void focusStatus();
	}
	async function withdraw() {
		const q = version.qc;
		if (!q) return;
		message = '';
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${base}/qc/${encodeURIComponent(q.id)}/withdraw`), {
			messages: QC_MESSAGES,
			done: WITHDRAWN
		});
		await settle(result, false);
		void focusStatus();
	}

	let shareOpen = $state(false);
	function share() {
		message = '';
		ended = '';
		if (blocked) shareTried = true;
		else shareOpen = true;
	}
	async function shared() {
		await invalidate('app:versions').catch(() => {});
	}

	// What the studio reads about telling the client follows the sending configuration (STUDIO-3).
	let sending = $state<Sending | null>(null);
	let reach = $state<Reach | null>(null);
	async function loadTold() {
		sending = await loadSending();
		if (actions.share || actions.unshare) reach = await loadReach(projectId);
	}
	onMount(loadTold);
	const NOT_NOTIFIED = $derived(clientNotified(sending, reach));
	let copyStatus = $state('');
	const clientLink = $derived(
		typeof window === 'undefined' ? `/projects/${projectId}/versions/${version.id}` : `${window.location.origin}/projects/${projectId}/versions/${version.id}`
	);
	async function copyLink() {
		copyStatus = '';
		try {
			await navigator.clipboard.writeText(clientLink);
			copyStatus = 'Link copied. Paste it into your message to the client.';
		} catch {
			copyStatus = 'The link could not be copied here: select it and copy it yourself.';
			linkField?.select();
		}
	}
	async function stop() {
		message = await stopUploads(mutator, projectId, version.id, version.uploading ?? []);
	}
	let linkField: HTMLInputElement | undefined = $state();

	async function unshare() {
		message = '';
		const ok = await confirmAction({
			title: `Take ${listTitle(version)} back from the client?`,
			body: 'The client stops seeing it straight away. It keeps its client number, and its files stay as they are: a version that was shown to the client can’t be changed or deleted, only shared again.',
			confirmLabel: 'Take back',
			cancelLabel: 'Keep it shared',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${base}/unshare`), {
			done: `${listTitle(version)} is no longer shown to the client.`
		});
		await settle(result, true);
	}

	/** The watermark choice shown; it goes back to the saved one when a save is refused. */
	let watermark = $state<string>(untrack(() => version.watermark_mode));
	$effect(() => {
		watermark = version.watermark_mode;
	});
	let watermarkBox = $state<HTMLElement>();
	async function setWatermark(value: string) {
		if (value === version.watermark_mode) return;
		message = '';
		const mode = value as WatermarkMode;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `${base}/watermark`, { mode }), {
			done: mode === 'off' ? `Watermark off for ${listTitle(version)}.` : `${listTitle(version)} follows the project’s watermark setting.`,
			trigger: watermarkBox?.querySelector('button') ?? null
		});
		if (result.status !== 'ok') watermark = version.watermark_mode;
		await settle(result, false);
	}

	async function remove() {
		message = '';
		const ok = await confirmAction({
			title: `Delete ${listTitle(version)}?`,
			body: `It has ${version.items.length === 1 ? '1 item' : `${version.items.length} items`} and was never shown to the client. The version is removed from this list; its record stays in the history.`,
			confirmLabel: 'Delete version',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', base), {
			done: `${listTitle(version)} deleted.`
		});
		await settle(result, true);
	}

	const inheritLabel = $derived(
		projectWatermark === null ? 'As the project' : `As the project (${projectWatermark ? 'on' : 'off'})`
	);
</script>

<div class="share-bar" data-testid="share-bar">
	<div class="buttons">
		{#if draft && has('ask')}
			<button type="button" class="btn" class:quiet={!isMain('ask')} aria-disabled={waiting} onclick={() => (qcOpen = true)} data-testid="ask-qc">
				Send for QC<span class="sr-only"> ({listTitle(version)})</span>
			</button>
		{/if}
		{#if draft && has('undo')}
			<button type="button" class="btn quiet" aria-disabled={waiting} onclick={undoShare} data-testid="undo-share">
				Undo sharing<span class="sr-only"> {listTitle(version)}</span>
			</button>
		{/if}
		{#if draft && has('withdraw')}
			<button type="button" class="btn quiet" aria-disabled={waiting} onclick={withdraw} data-testid="withdraw-qc">
				Withdraw<span class="sr-only"> {listTitle(version)} from QC</span>
			</button>
		{/if}
		{#if draft ? !!shareBtn : actions.share}
			<button
				type="button"
				class="btn"
				class:quiet={!!draft && !isMain(shareBtn?.key)}
				class:text={shareBtn?.key === 'share_without'}
				aria-disabled={blocked ? 'true' : waiting}
				aria-describedby={blocked ? `${uid}-why` : undefined}
				onclick={share}
				data-testid="share-button"
			>
				{shareBtn?.label ?? 'Share with client'}<span class="sr-only"> ({listTitle(version)})</span>
			</button>
		{/if}
		{#if actions.unshare}
			<button type="button" class="btn quiet" aria-disabled={waiting} onclick={unshare} data-testid="unshare-button">
				Take back<span class="sr-only"> {listTitle(version)}</span>
			</button>
		{/if}
		{#if actions.watermark && version.kind === 'review'}
			<div class="watermark" bind:this={watermarkBox} data-testid="version-watermark">
				<span>Watermark</span>
				<Select
					bind:value={watermark}
					label="Watermark"
					options={[
						{ value: 'inherit', label: inheritLabel },
						{ value: 'off', label: 'Off for this version' }
					]}
					disabled={!!waiting}
					onValueChange={setWatermark}
				/>
			</div>
		{/if}
	</div>
	{#if version.visibility === 'shared'}
		<div class="send-link" data-testid="send-link">
			<p class="hint">{NOT_NOTIFIED}</p>
			<div class="link-row">
				<label class="sr-only" for="{uid}-link">Link for the client to {listTitle(version)}</label>
				<input id="{uid}-link" class="input" type="text" readonly value={clientLink} bind:this={linkField} onfocus={(e) => e.currentTarget.select()} />
				<button type="button" class="btn quiet" onclick={copyLink} data-testid="copy-link">
					Copy link<span class="sr-only">{' '}for the client to {listTitle(version)}</span>
				</button>
			</div>
			<p class="sr-only" role="status" aria-live="polite">{copyStatus}</p>
			{#if copyStatus}<p class="hint" aria-hidden="true">{copyStatus}</p>{/if}
		</div>
	{/if}
	{#if ended}<p class="hint" role="status" data-testid="share-ended">{ended}</p>{/if}
	{#if version.visibility === 'shared' && sharing && !holdsShare}<p class="hint">{answersBy(company, '')}</p>{/if}
	{#if status}
		<p class={status.kind === 'ok' ? 'hint ok' : 'hint'} tabindex="-1" bind:this={statusLine} data-testid="qc-status">{status.text}</p>
		{#if waitText}<p class="hint" role="status" data-testid="share-wait">{waitText}</p>{:else if draft?.note}<p class="hint">{draft.note}</p>{/if}
	{/if}
	{#if (draft ? !!shareBtn : actions.share) && blocked}
		<p class="hint" id="{uid}-why" class:emphasis={shareTried} data-testid="share-blocked">
			{blocked}
		</p>
		{#if !arriving && version.uploading?.length}
			<button type="button" class="btn quiet small stop" aria-disabled={waiting} onclick={stop} data-testid="stop-uploads">
				Stop waiting for {uploaderNames(version.uploading)}
			</button>
		{/if}
	{/if}
	<FormMessage {message} />
	<!-- Last and quiet, named by what goes: a red "Delete" among the sharing buttons was as loud as
	     "Share with client" and did not say what it deletes (UI audit 23 Dec, 68). -->
	{#if actions.remove}
		<button type="button" class="btn text small danger-link remove" aria-disabled={waiting} onclick={remove} data-testid="delete-version">
			Delete {listTitle(version)}
		</button>
	{/if}
</div>

<QcDialog
	bind:open={qcOpen}
	{projectId}
	versionId={version.id}
	about={`${milestoneName}, ${listTitle(version)}`}
	onasked={() => void invalidate('app:versions').catch(() => {})}
/>
<ShareDialog
	bind:open={shareOpen}
	{projectId}
	versionId={version.id}
	{milestoneName}
	{company}
	items={version.items.map((i) => i.slot_name)}
	name={`${milestoneName}, ${listTitle(version)}`}
	qc={version.qc ?? null}
	required={sharing?.qcRequired ?? false}
	{holdsShare}
	onshared={shared}
/>

<style>
	.share-bar {
		display: grid;
		gap: var(--space-2);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.watermark {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-2);
	}
	.watermark :global(.ui-field) {
		width: auto;
		min-width: 14rem;
	}
	.stop {
		justify-self: start;
	}
	.danger-link {
		color: var(--danger);
	}
	.remove {
		justify-self: start;
		padding-inline: 0;
	}
	.send-link {
		display: grid;
		gap: var(--space-2);
	}
	.send-link p {
		margin: 0;
	}
	.link-row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.link-row .input {
		flex: 1 1 14rem;
		min-width: 0;
		min-height: var(--hit);
	}
	.hint.emphasis {
		color: var(--text-strong);
	}
	@media (max-width: 480px) {
		.buttons .btn {
			flex: 1 1 100%;
		}
		.watermark {
			flex: 1 1 100%;
			justify-content: space-between;
		}
	}
</style>
