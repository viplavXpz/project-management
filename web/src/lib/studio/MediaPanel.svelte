<!-- Watermark of the project, set rarely: in the side panel behind "...". -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, NETWORK_ERROR, useMutator } from '$lib/ui/mutate.svelte';

	let { projectId, can, initial = null, onsaved }: {
		projectId: string;
		can: string[];
		/** Whether the watermark is on, when the page already loaded it: then nothing is asked again. */
		initial?: boolean | null;
		onsaved?: () => void;
	} = $props();

	interface MediaSettings {
		watermark_enabled: boolean;
	}

	const mutator = useMutator();
	// svelte-ignore state_referenced_locally
	let settings = $state<MediaSettings | null>(initial === null ? null : { watermark_enabled: initial });
	let message = $state('');

	onMount(async () => {
		if (settings) return;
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
		else {
			if (settings) settings = { watermark_enabled: on };
			onsaved?.();
		}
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
