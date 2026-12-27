<script lang="ts">
	/** Cover for leave, as it runs now: "Rina covers Ravi · Running now", with End cover. */
	import { rowDay } from '$lib/format';
	import { sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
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
		// Asked first (UX round 2, no. 13): one press ended it.
		const ok = await confirmAction({
			title: `End ${c.covering_name}'s cover for ${c.covered_name}?`,
			body: `${c.covering_name} stops covering for ${c.covered_name} from now.`,
			confirmLabel: 'End cover',
			cancelLabel: 'Keep it'
		});
		if (!ok) return;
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

	const day = (d: string) => rowDay(d);
</script>

<FormMessage {message} {attempt} />
{#if covers.length === 0}
	<!-- One quiet line while nothing runs: the button to set it up is on each rep's row above. -->
	<p class="none" data-testid="day-covers">Cover for leave: nobody is covering for anyone. Use “Set up cover” on a rep's row.</p>
{:else}
<List label="Cover for leave" count={covers.length} testid="day-covers">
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
{/if}

<style>
	.none {
		margin: 0;
		color: var(--text-2);
	}
</style>
