<!--
	The actions on one studio version: Share with the client (confirmed, listing the items it
	will show), Unshare (confirmed), the version's watermark, and Delete for versions never shown
	to the client. Only actions the API would allow are offered (`versionActions`); Share stays
	visible but inactive while it is blocked, with the reason as text next to it.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { clientNotified, loadReach, loadSending, type Reach, type Sending } from '$lib/notify/sending';
	import type { VersionStudio, WatermarkMode } from '$lib/media/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator, type MutateResult } from '$lib/ui/mutate.svelte';
	import { uploadActivity } from '$lib/upload/activity.svelte';
import { shareQuestion, studioTitle, type VersionActions } from './versions';

	let {
		projectId,
		version,
		actions,
		projectWatermark
	}: {
		projectId: string;
		version: VersionStudio;
		actions: VersionActions;
		/** The project's watermark switch (what `inherit` follows), when known. */
		projectWatermark: boolean | null;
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
		'already_shared',
		'not_shared',
		'files_not_ready',
		'empty_version',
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

	async function share() {
		message = '';
		if (blocked) {
			shareTried = true;
			return;
		}
		// The question says how the client is told: never before that is known.
		await loadTold();
		const q = shareQuestion(version);
		const ok = await confirmAction({
			title: q.title,
			body: q.body,
			items: q.items,
			itemsLabel: 'What the client will see:',
			after: NOT_NOTIFIED,
			confirmLabel: 'Share with client',
			cancelLabel: 'Not yet'
		});
		if (!ok) return;
		await shareNow(false);
	}

	async function shareNow(discardDrafts: boolean) {
		const url = discardDrafts ? `${base}/share?discard_drafts=true` : `${base}/share`;
		const result = await mutator.run<{ client_number: number }>(() => sendJson(fetch, 'POST', url), {
			done: (d) =>
				`${d ? `${studioTitle(version)} is shared with the client as Version ${d.client_number}.` : 'Shared with the client.'} ${NOT_NOTIFIED}`
		});
		// RACE-3: the client is writing feedback on the version they have now; sharing this one
		// discards what they have not sent, so the Lead decides.
		if (result.status === 'error' && result.code === 'client_drafting' && !discardDrafts) {
			const go = await confirmAction({
				title: 'The client is writing feedback',
				body: 'The client has comments they have not sent yet on the version they have now. If you share this version, those unsent comments are discarded: they can no longer send them.',
				confirmLabel: 'Share and discard their drafts',
				cancelLabel: 'Wait for their feedback',
				danger: true
			});
			if (go) return shareNow(true);
			message = 'Not shared: the client is still writing feedback on the version they have now.';
			return;
		}
		await settle(result, true);
	}

	// What the studio reads about telling the client follows the sending configuration (STUDIO-3).
	let sending = $state<Sending | null>(null);
	let reach = $state<Reach | null>(null);
	async function loadTold() {
		sending = await loadSending();
		reach = await loadReach(projectId);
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
	let linkField: HTMLInputElement | undefined = $state();

	async function unshare() {
		message = '';
		const ok = await confirmAction({
			title: `Take ${studioTitle(version)} back from the client?`,
			body: 'The client stops seeing it straight away. It keeps its client number, and its files stay as they are: a version that was shown to the client can’t be changed or deleted, only shared again.',
			confirmLabel: 'Unshare',
			cancelLabel: 'Keep it shared',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${base}/unshare`), {
			done: `${studioTitle(version)} is no longer shown to the client.`
		});
		await settle(result, true);
	}

	async function setWatermark(e: Event) {
		message = '';
		const select = e.currentTarget as HTMLSelectElement;
		const mode = select.value as WatermarkMode;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `${base}/watermark`, { mode }), {
			done: mode === 'off' ? `Watermark off for ${studioTitle(version)}.` : `${studioTitle(version)} follows the project’s watermark setting.`,
			trigger: select
		});
		if (result.status !== 'ok') select.value = version.watermark_mode;
		await settle(result, false);
	}

	async function remove() {
		message = '';
		const ok = await confirmAction({
			title: `Delete ${studioTitle(version)}?`,
			body: `It has ${version.items.length === 1 ? '1 item' : `${version.items.length} items`} and was never shown to the client. The version is removed from this list; its record stays in the history.`,
			confirmLabel: 'Delete version',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', base), {
			done: `${studioTitle(version)} deleted.`
		});
		await settle(result, true);
	}

	const inheritLabel = $derived(
		projectWatermark === null ? 'As the project' : `As the project (${projectWatermark ? 'on' : 'off'})`
	);
</script>

<div class="share-bar" data-testid="share-bar">
	<div class="buttons">
		{#if actions.share}
			<button
				type="button"
				class="btn"
				aria-disabled={blocked ? 'true' : waiting}
				aria-describedby={blocked ? `${uid}-why` : undefined}
				onclick={share}
				data-testid="share-button"
			>
				Share with client<span class="sr-only"> ({studioTitle(version)})</span>
			</button>
		{/if}
		{#if actions.unshare}
			<button type="button" class="btn secondary" aria-disabled={waiting} onclick={unshare} data-testid="unshare-button">
				Unshare<span class="sr-only"> {studioTitle(version)}</span>
			</button>
		{/if}
		{#if actions.watermark && version.kind === 'review'}
			<label class="watermark">
				<span>Watermark</span>
				<select class="input" value={version.watermark_mode} onchange={setWatermark} aria-disabled={waiting} data-testid="version-watermark">
					<option value="inherit">{inheritLabel}</option>
					<option value="off">Off for this version</option>
				</select>
			</label>
		{/if}
		{#if actions.remove}
			<button type="button" class="link-button danger-link" aria-disabled={waiting} onclick={remove} data-testid="delete-version">
				Delete<span class="sr-only"> {studioTitle(version)}</span>
			</button>
		{/if}
	</div>
	{#if version.visibility === 'shared'}
		<div class="send-link" data-testid="send-link">
			<p class="hint">{NOT_NOTIFIED}</p>
			<div class="link-row">
				<label class="sr-only" for="{uid}-link">Link for the client to {studioTitle(version)}</label>
				<input id="{uid}-link" class="input" type="text" readonly value={clientLink} bind:this={linkField} onfocus={(e) => e.currentTarget.select()} />
				<button type="button" class="btn secondary" onclick={copyLink} data-testid="copy-link">
					Copy link<span class="sr-only">{' '}for the client to {studioTitle(version)}</span>
				</button>
			</div>
			<p class="sr-only" role="status" aria-live="polite">{copyStatus}</p>
			{#if copyStatus}<p class="hint" aria-hidden="true">{copyStatus}</p>{/if}
		</div>
	{/if}
	{#if actions.share && blocked}
		<p class="hint" id="{uid}-why" class:emphasis={shareTried} data-testid="share-blocked">
			{blocked}
		</p>
	{/if}
	<FormMessage {message} />
</div>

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
	.watermark .input {
		width: auto;
		min-height: 44px;
	}
	.danger-link {
		color: var(--danger);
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
		min-height: 44px;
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
