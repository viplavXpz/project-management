<!-- The redesign's components (docs/ui-components.md), each once, with pretend saves. -->
<script lang="ts">
	import ActionBar from '$lib/ui/ActionBar.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import NowBlock from '$lib/ui/NowBlock.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import Status from '$lib/ui/Status.svelte';
	import TopBar from '$lib/ui/TopBar.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import { usePanel } from '$lib/ui/panel.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { DayRange } from '$lib/ui/types';

	const people = [
		{ value: 'arjun', label: 'Arjun Rao', hint: 'Modelling' },
		{ value: 'meera', label: 'Meera Nair', hint: 'Lighting' }
	];
	const kinds: StatusKind[] = ['not_started', 'in_progress', 'with_client', 'done', 'at_risk', 'late'];

	let name = $state('Modelling');
	let person = $state('arjun');
	let team = $state<string[]>(['arjun']);
	let dates = $state<DayRange>({ start: '2026-12-01', end: '2026-12-08' });
	let day = $state('2026-12-22');
	let progress = $state<StatusKind>('in_progress');
	/** Every save that arrived, in order. */
	let log = $state<string[]>([]);

	/** A pretend API call: slow enough that two fast edits overlap; "bad" is refused. */
	async function send(what: string, apply: () => void): Promise<Response> {
		await new Promise((r) => setTimeout(r, 250));
		if (what.includes('bad')) {
			return Response.json({ error: 'name_taken' }, { status: 422 });
		}
		apply();
		log = [...log, what];
		return new Response(null, { status: 204 });
	}

	let note = $state('');
	const panel = usePanel({ dirty: () => note !== '' });
	const rows = [
		{ id: 'm1', name: 'Hero film', detail: 'Version 1, feedback due Fri 4 Dec', date: 'Fri 4 Dec', kind: 'with_client' as const, text: undefined },
		{ id: 'm2', name: 'Final delivery with a long name that has to wrap somewhere sensible', detail: 'Lena', date: 'Tue 22 Dec', kind: 'late' as const, text: '3 days late' }
	];
	const open = $derived(rows.find((r) => r.id === panel.id));
	$effect(() => {
		void panel.id;
		note = '';
	});

	let moved = $state('Arjun');
	let folded = $state(true);
	let tried = $state(false);
	let field = $state('');
	let role = $state('');
	let last = $state('none');
	let needs = $state(true);
</script>

<section aria-labelledby="r-top" data-testid="kit-topbar">
	<h2 id="r-top">TopBar, focused form</h2>
	<div class="frame">
		<TopBar person="Lena Roy" account={[{ label: 'Sign out', onselect: () => (last = 'sign out') }]} focused={{ title: 'Hero film 16:9', back: { label: 'Alpha', href: '/dev/ui-kit' } }} />
	</div>
</section>

<section data-testid="kit-header">
	<PageHeader
		title="Alpha"
		parent={{ label: 'Kestrel', href: '/dev/ui-kit' }}
		meta="Delivery Tue 22 Dec"
		menu={[{ label: 'Archive', danger: true, onselect: () => (last = 'archive') }, { label: 'Edit details', onselect: () => (last = 'edit') }]}
	>
		{#snippet status()}<Status kind="at_risk" text="At risk: Modelling is 3 days late" />{/snippet}
	</PageHeader>
	<p>Last action: <span data-testid="r-last">{last}</span></p>
</section>

<section data-testid="kit-now">
	<!-- One NowBlock whose props change: it can only announce a change it lives through. -->
	<NowBlock
		sentence={needs ? 'Waiting for Kestrel to confirm the plan' : undefined}
		detail="Due tomorrow, Thu 3 Dec"
		action={{ label: 'Client said…', onclick: () => (needs = false) }}
		second={{ label: 'Copy message', onclick: () => toast('Message copied') }}
		more={[{ sentence: '9 comments are not assigned', detail: 'Hero film, Version 1', action: { label: 'Assign 9 comments', onclick: () => (last = 'assign') } }]}
		nothing="Nothing for you. Next: Extra review, Tue 22 Dec"
	/>
</section>

<section data-testid="kit-list">
	<List label="Milestones" count={2}>
		{#each rows as r (r.id)}
			<ListRow
				name={r.name}
				onopen={() => panel.open(r.id)}
				selected={panel.id === r.id}
				detail={r.detail}
				date={r.date}
				menu={[{ label: 'Move up', onselect: () => (last = `up ${r.id}`) }, { label: 'Remove', danger: true, onselect: () => (last = 'remove') }]}
				testid="row-{r.id}"
			>
				{#snippet status()}<Status kind={r.kind} text={r.text} />{/snippet}
			</ListRow>
		{/each}
	</List>
	<List label="Waiting on clients" count={1}>
		<ListRow name="Beta" href="/dev/ui-kit#beta" detail="Plan sent Mon 30 Nov" action={{ label: 'Client said…', name: 'Client said… about Beta', onclick: () => (last = 'beta') }} />
	</List>
	<List label="Finished" count={1} foldable bind:folded>
		<ListRow name="Concept" detail="Done Thu 12 Nov" dense />
	</List>
	<List label="Filtered" count={0}>
		{#snippet empty()}<EmptyState line="No comments for Arjun." action={{ label: 'Clear', onclick: () => (last = 'clear') }} />{/snippet}
	</List>
	<SidePanel key={open ? panel.id : null} title={open?.name ?? ''} onclose={panel.close}>
		<p>{open?.detail}</p>
		<Field label="Note" width="full">
			{#snippet children(a)}<textarea class="input" rows="3" bind:value={note} {...a.input}></textarea>{/snippet}
		</Field>
		{#snippet footer()}<button type="button" class="btn" onclick={() => (note = '')}>Save note</button>{/snippet}
	</SidePanel>
</section>

<section data-testid="kit-inline">
	<h2>InlineEdit</h2>
	<div class="pairs">
		<span>Name</span>
		<InlineEdit as="text" label="Milestone name" value={name} maxlength={80} messages={{ name_taken: 'Another milestone has this name.' }} save={(v) => send(`name ${v}`, () => (name = v))} done={(v) => `Renamed to ${v}`} testid="inline-name" />
		<span>Person</span>
		<InlineEdit as="person" label="Person on Modelling" value={person} options={people} save={(v) => send(`person ${v}`, () => (person = v))} />
		<span>People</span>
		<InlineEdit as="people" label="People on Lighting" value={team} options={people} save={(v) => send(`team ${v.join('+')}`, () => (team = v))} />
		<span>Dates</span>
		<InlineEdit as="dates" label="Dates of Modelling" value={dates} save={(v) => send(`dates ${v.start} ${v.end}`, () => (dates = v))} />
		<span>Day</span>
		<InlineEdit as="date" label="Delivery date" value={day} save={(v) => send(`day ${v}`, () => (day = v))} />
		<span>Status</span>
		<InlineEdit as="status" label="Status of Modelling" value={progress} states={['not_started', 'in_progress', 'done']} save={(v) => send(`status ${v}`, () => (progress = v))} />
		<span>Locked</span>
		<InlineEdit as="text" label="Client name" value="Kestrel" readonly save={() => send('never', () => {})} />
	</div>
	<p>Arrived: <span data-testid="inline-log">{log.join(', ') || 'none'}</span></p>
</section>

<section data-testid="kit-status">
	<h2>Status</h2>
	<p class="wrap">{#each kinds as k (k)}<Status kind={k} />{/each}</p>
</section>

<section data-testid="kit-buttons">
	<h2>Buttons</h2>
	<p class="wrap">
		<button type="button" class="btn">Main</button>
		<button type="button" class="btn quiet">Quiet</button>
		<button type="button" class="btn text">Text</button>
		<button type="button" class="btn" aria-disabled="true">Sending</button>
		<button
			type="button"
			class="btn quiet"
			onclick={async () => {
				last = (await confirmAction({ title: 'Remove Concept?', body: 'Its files are removed with it. This cannot be undone.', confirmLabel: 'Remove Concept', danger: true })) ? 'removed' : 'kept';
			}}>Remove…</button
		>
	</p>
</section>

<section data-testid="kit-field">
	<h2>Field</h2>
	<Field label="Project name" hint="The client reads it" error={tried && !field ? 'Type a project name' : null}>
		{#snippet children(a)}<input class="input" bind:value={field} {...a.input} />{/snippet}
	</Field>
	<Field label="Who decides" optional>
		{#snippet children(a)}<Select bind:value={role} options={people} {...a.kit} />{/snippet}
	</Field>
	<button type="button" class="btn quiet" onclick={() => (tried = true)}>Check</button>
</section>

<section data-testid="kit-toast">
	<h2>Toast</h2>
	<p>Person: <span data-testid="moved">{moved}</span></p>
	<p class="wrap">
		<button
			type="button"
			class="btn quiet"
			onclick={() => {
				moved = 'Meera';
				toast('Hero film moved to Meera', { undo: () => (moved = 'Arjun') });
			}}>Move to Meera</button
		>
		<button type="button" class="btn quiet" onclick={() => toast('We could not save it. Try again.', 'error')}>Fail</button>
	</p>
</section>

<ActionBar
	label="Review"
	note="2 by Dev, 1 by you. Uses round 1 of 3."
	main={{ label: 'Send 3 comments', onclick: () => (last = 'send') }}
	menu={[{ label: 'General comment', onselect: () => (last = 'general') }]}
/>

<style>
	section {
		min-width: 0;
	}
	.frame {
		border: 1px solid var(--border);
	}
	.pairs {
		display: grid;
		grid-template-columns: 6rem minmax(0, 1fr);
		align-items: center;
		color: var(--text-strong);
	}
	.pairs > span {
		font: var(--t-label);
		color: var(--text-2);
	}
	.wrap {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3) var(--space-4);
	}
</style>
