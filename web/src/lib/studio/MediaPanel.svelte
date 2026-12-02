<!-- Watermark and 4K previews of the project, set rarely: in the side panel behind "...". -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, NETWORK_ERROR, useMutator } from '$lib/ui/mutate.svelte';

	let { projectId, can, archived }: { projectId: string; can: string[]; archived: boolean } = $props();

	interface MediaSettings {
		watermark_enabled: boolean;
		proxy_4k: boolean;
	}

	const mutator = useMutator();
	let settings = $state<MediaSettings | null>(null);
	let message = $state('');

	onMount(async () => {
		try {
			const res = await api(fetch, `/api/projects/${projectId}/media-settings`);
			if (!res.ok) throw new Error();
			settings = await res.json();
		} catch {
			message = NETWORK_ERROR;
		}
	});

	async function set(box: HTMLInputElement, path: string, body: Record<string, boolean>, done: string) {
		message = '';
		const on = box.checked;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `/api/projects/${projectId}/${path}`, body), { done, trigger: box });
		if (result.status !== 'ok') box.checked = !on;
		message = messageOf(result);
	}
</script>

{#if settings}
	{#if can.includes('watermark.manage')}
		<label>
			<input
				type="checkbox"
				checked={settings.watermark_enabled}
				data-testid="project-watermark"
				onchange={(e) =>
					set(e.currentTarget, 'watermark', { enabled: e.currentTarget.checked }, e.currentTarget.checked ? 'Watermark on for this project.' : 'Watermark off for this project.')}
			/>
			<span>
				Watermark on review media
				<small data-testid="watermark-help">Artists and clients see the same watermark, each with their own name, email and the time. Versions can switch it off one by one.</small>
			</span>
		</label>
	{/if}
	{#if can.includes('project.edit')}
		<label>
			<input
				type="checkbox"
				checked={settings.proxy_4k}
				disabled={archived}
				data-testid="project-4k"
				onchange={(e) =>
					set(
						e.currentTarget,
						'media-settings',
						{ proxy_4k: e.currentTarget.checked },
						e.currentTarget.checked ? '4K previews on for files processed from now on.' : '4K previews off for files processed from now on.'
					)}
			/>
			<span>4K previews<small>For files processed from now on.</small></span>
		</label>
	{/if}
{:else if !message}
	<p role="status">Loading.</p>
{/if}
<FormMessage {message} />

<style>
	label {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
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
</style>
