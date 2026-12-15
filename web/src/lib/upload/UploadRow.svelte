<script lang="ts">
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { formatBytes } from '$lib/media/format';
	import { progressText } from './plan';
	import type { UploadItem } from './client.svelte';

	/**
	 * One upload: its name as the progress bar's visible label, the state in words (never colour
	 * alone), "1.2 GB of 4.4 GB · about 6 min left", and Pause/Resume, Cancel and Remove buttons
	 * named with the file. Pause and Resume are one button whose name changes, so focus stays on it.
	 */
	let {
		item,
		actionError = '',
		ontoggle,
		oncancel,
		onremove
	}: {
		item: UploadItem;
		/** A refusal of the last action on this row (for example a cancel that did not go through). */
		actionError?: string;
		ontoggle: () => void;
		oncancel: () => void;
		onremove: () => void;
	} = $props();

	const progressId = $derived(`${item.id}-progress`);
	const detailId = $derived(`${item.id}-detail`);
	const errorId = $derived(`${item.id}-error`);
	const percent = $derived(item.size > 0 ? Math.floor((item.sent / item.size) * 100) : 0);
	const hashPercent = $derived(item.size > 0 ? Math.floor(((item.hashedBytes ?? 0) / item.size) * 100) : 0);

	const status = $derived.by(() => {
		switch (item.state) {
			case 'queued':
				return 'Waiting';
			case 'uploading':
				return `Uploading · ${percent} %`;
			case 'hashing':
				return `Checking the file · ${hashPercent} %`;
			case 'paused':
				return `Paused · ${percent} %`;
			case 'offline':
				return 'Paused: connection lost';
			case 'completing':
				return 'Finishing';
			case 'processing':
				return 'Uploaded · being prepared';
			case 'ready':
				return 'Ready';
			case 'failed':
				return 'Failed';
		}
	});

	const detail = $derived.by(() => {
		switch (item.state) {
			case 'queued':
				return `${formatBytes(item.size)} · starts when the file before it is done`;
			case 'uploading':
				return progressText(item.sent, item.size, item.etaSeconds);
			case 'paused':
				return progressText(item.sent, item.size, undefined);
			case 'offline':
				return `${progressText(item.sent, item.size, undefined)} · it carries on when the connection is back`;
			case 'hashing':
				return `Every part is sent. Checking ${formatBytes(item.hashedBytes ?? 0)} of ${formatBytes(item.size)}`;
			case 'completing':
				return `${formatBytes(item.size)} sent. Putting the file together`;
			case 'processing':
				return 'It is being prepared in the background. You can leave this page.';
			case 'ready':
				return `${formatBytes(item.size)} · ready to view`;
			case 'failed':
				return item.sent > 0 ? progressText(item.sent, item.size, undefined) : formatBytes(item.size);
		}
	});

	const canToggle = $derived(
		item.state === 'uploading' ||
			item.state === 'hashing' ||
			item.state === 'offline' ||
			item.state === 'paused' ||
			(item.state === 'failed' && !!item.canRetry)
	);
	const toggleLabel = $derived(item.state === 'paused' || item.state === 'failed' ? 'Resume' : 'Pause');
	const canCancel = $derived(
		item.state === 'queued' ||
			item.state === 'uploading' ||
			item.state === 'hashing' ||
			item.state === 'offline' ||
			item.state === 'paused' ||
			(item.state === 'failed' && !!item.canRetry && !!item.sessionId)
	);
	const canRemove = $derived(
		item.state === 'ready' || item.state === 'processing' || (item.state === 'failed' && !canCancel)
	);
	const described = $derived([detailId, item.error ? errorId : ''].filter(Boolean).join(' '));
</script>

<li class="row" data-testid="upload-row" data-state={item.state}>
	<div class="head">
		<label class="name" for={progressId}>{item.name}</label>
		<span class="status" class:bad={item.state === 'failed'} class:good={item.state === 'ready'}>
			{status}
		</span>
	</div>
	{#if item.itemName}
		<p class="detail muted" data-testid="upload-item-name">Into the item “{item.itemName}”</p>
	{/if}
	<!-- A file that failed for good has no progress to show: its reason says what happened. -->
	<progress
		class:gone={item.state === 'failed' && !item.canRetry}
		id={progressId}
		max={Math.max(1, item.size)}
		value={item.state === 'hashing' ? (item.hashedBytes ?? 0) : item.sent}
		aria-describedby={described}
	>
		{item.state === 'hashing' ? hashPercent : percent} %
	</progress>
	<p class="detail muted" id={detailId}>{detail}</p>
	{#if item.error}
		<p class="error-text problem" id={errorId}>{item.error}</p>
	{/if}
	{#if item.note}
		<p class="note">{item.note}</p>
	{/if}
	<FormMessage message={actionError} />
	{#if canToggle || canCancel || canRemove}
		<div class="actions">
			{#if canToggle}
				<button
					type="button"
					class="btn quiet"
					onclick={ontoggle}
					aria-describedby={item.error ? errorId : undefined}
				>
					{toggleLabel}<span class="sr-only"> upload of {item.name}</span>
				</button>
			{/if}
			{#if canCancel}
				<button type="button" class="btn quiet" onclick={oncancel}>
					Cancel<span class="sr-only"> upload of {item.name}</span>
				</button>
			{/if}
			{#if canRemove}
				<button type="button" class="btn quiet small" onclick={onremove}>
					Remove<span class="sr-only"> {item.name} from the list</span>
				</button>
			{/if}
		</div>
	{/if}
</li>

<style>
	.row {
		list-style: none;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-2);
		display: grid;
		gap: var(--space-2);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-2);
		align-items: baseline;
	}
	.name {
		font-weight: 600;
		color: var(--text-strong);
		overflow-wrap: anywhere;
		min-width: 0;
	}
	.status {
		color: var(--text-2);
		white-space: nowrap;
	}
	.status.bad {
		color: var(--danger);
		font-weight: 600;
	}
	.status.good {
		color: var(--success);
		font-weight: 600;
	}
	progress {
		width: 100%;
		height: 10px;
	}
	progress.gone {
		display: none;
	}
	.detail,
	.problem,
	.note {
		margin: 0;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.actions .btn {
		min-height: var(--hit);
	}
</style>
