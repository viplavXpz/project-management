<script lang="ts">
	/** Cover for leave, as it runs now: "Rina covers Ravi · Running now", with End cover. */
	import { sendJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import type { CoverView } from './types';

	let { covers, onchanged }: { covers: CoverView[]; onchanged: () => void | Promise<void> } = $props();

	const mutator = createMutator();
	let message = $state('');
	let attempt = $state(0);

	async function end(c: CoverView) {
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/cover/${c.id}`), {
			done: `Cover for ${c.covered_name} ended`,
			invalidate: false,
			onOk: async () => {
				await onchanged();
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}

	const day = (d: string) =>
		new Date(`${d}T00:00:00`).toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short' });
</script>

<FormMessage {message} {attempt} />
<List label="Cover for leave" count={covers.length} testid="day-covers">
	{#snippet empty()}<EmptyState line="Nobody is covering for anyone. Use a rep's menu above to set up cover." />{/snippet}
	{#each covers as c (c.id)}
		<ListRow
			name="{c.covering_name} covers {c.covered_name}"
			detail={c.active ? 'Running now' : 'Not started yet'}
			date="{day(c.from_on)} to {day(c.to_on)}"
			action={{ label: 'End cover', onclick: () => end(c) }}
			testid="cover-row"
		/>
	{/each}
</List>
