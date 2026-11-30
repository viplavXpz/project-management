<!--
	The actions on one studio version: Share with the client (confirmed, listing the items it
	will show), Unshare (confirmed), the version's watermark, and Delete for versions never shown
	to the client. Only actions the API would allow are offered (`versionActions`); Share stays
	visible but inactive while it is blocked, with the reason as text next to it.
-->
<script lang="ts">
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import type { VersionStudio, WatermarkMode } from '$lib/media/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator, type MutateResult } from '$lib/ui/mutate.svelte';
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

	/** Refusals that mean the page is out of date: show them, then load what is true now. */
	const STALE = new Set(['already_shared', 'not_shared', 'files_not_ready', 'empty_version', 'version_shared', 'version_frozen']);
	async function settle(result: MutateResult, confirmed: boolean) {
		message = messageOf(result, { confirmed });
		if (result.status === 'error' && result.code && STALE.has(result.code)) {
			await invalidate('app:versions').catch(() => {});
		}
	}

	async function share() {
		message = '';
		if (actions.shareBlocked) {
			shareTried = true;
			return;
		}
		const q = shareQuestion(version);
		const ok = await confirmAction({
			title: q.title,
			body: q.body,
			items: q.items,
			confirmLabel: 'Share with client',
			cancelLabel: 'Not yet'
		});
		if (!ok) return;
		const result = await mutator.run<{ client_number: number }>(() => sendJson(fetch, 'POST', `${base}/share`), {
			done: (d) => (d ? `${studioTitle(version)} is shared with the client as Version ${d.client_number}.` : 'Shared with the client.')
		});
		await settle(result, true);
	}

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
				aria-disabled={actions.shareBlocked ? 'true' : waiting}
				aria-describedby={actions.shareBlocked ? `${uid}-why` : undefined}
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
				<select class="field" value={version.watermark_mode} onchange={setWatermark} aria-disabled={waiting} data-testid="version-watermark">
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
	{#if actions.share && actions.shareBlocked}
		<p class="hint" id="{uid}-why" class:emphasis={shareTried} data-testid="share-blocked">
			{actions.shareBlocked}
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
	.watermark .field {
		width: auto;
		min-height: 44px;
	}
	.danger-link {
		color: var(--danger);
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
