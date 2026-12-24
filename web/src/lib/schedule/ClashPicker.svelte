<script lang="ts">
	/**
	 * A double-booking, one person and one period: "Meera has 2 jobs, 7–9 Dec", each job with the
	 * people who can take it: free artists first, then artists booked on some of its days (it says
	 * how many), then free people who run projects. Each job has one "Give to" list and a Give button
	 * (UI audit 23 Dec, 66: a wall of name buttons said nothing of what pressing one does). Nobody is
	 * chosen at first, so one press never gives a job to whoever is sorted first (24 Dec, stu 11):
	 * the person is picked, then Give says to whom. Only jobs the caller may give away are offered.
	 */
	import { istToday } from '$lib/format';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { formatRange } from './dates';
	import type { ChangeFlow } from './change.svelte';
	import type { BarModel, Clash } from './layout';

	let {
		open = $bindable(false),
		clash,
		flow,
		free
	}: {
		open?: boolean;
		clash: Clash;
		flow: ChangeFlow;
		/** Who can take a job: id, name, and on how many of its working days they are booked already. */
		free: (bar: BarModel) => { id: string; name: string; busy: number; days: number }[];
	} = $props();

	let message = $state('');
	let attempt = $state(0);
	// UX 6.2: a job that has already ended is not offered: giving it away changes nothing now.
	const today = istToday();
	const live = $derived(clash.jobs.filter((b) => b.end >= today));
	const ended = $derived(clash.jobs.length - live.length);
	const jobs = $derived(live.slice(0, 8));
	/** Who each job goes to, by its key; nobody until the person picks. */
	let chosen = $state<Record<string, string>>({});
	const label = (p: { name: string; busy: number; days: number }) => (p.busy > 0 ? `${p.name}, busy ${p.busy} of ${p.days} days` : `${p.name}, free`);

	async function give(bar: BarModel, to: string) {
		message = '';
		if (!to) {
			message = `Choose who gets ${bar.name} first.`;
			attempt++;
			return;
		}
		// One click still gives it; the toast names what moved, with Undo for 10 seconds.
		const name = free(bar).find((p) => p.id === to)?.name ?? 'them';
		const from = clash.personId;
		const answer = await flow.submit(bar, { assignee: { from, to } }, [], undefined, {
			said: `${bar.name} given to ${name}`,
			undo: () => void flow.submit(bar, { assignee: { from: to, to: from } }, [], undefined, { said: `${bar.name} is back with ${clash.person}` })
		});
		if (answer?.kind === 'refused') {
			message = answer.message;
			attempt++;
			return;
		}
		open = false;
	}
</script>

<Dialog bind:open title={`${clash.person}: ${clash.jobs.length} at once, ${formatRange(clash.start, clash.end)}`} size="md">
	<p class="lead">Give a job to someone else and it comes off {clash.person}'s days. You can undo it.</p>
	<ul class="jobs" data-testid="clash-jobs">
		{#each jobs as bar (bar.key)}
			{@const people = bar.canAssign ? free(bar) : []}
			<li>
				<p class="name">{bar.name}</p>
				<p class="meta">{bar.projectName}, {formatRange(bar.start, bar.end)}</p>
				{#if people.length > 0}
					{@const to = chosen[bar.key] ?? ''}
					<div class="give">
						<div class="pick">
							<Select
								label={`Give ${bar.name} to`}
								value={to}
								placeholder="Choose a person"
								options={people.map((p) => ({ value: p.id, label: label(p) }))}
								onValueChange={(v) => (chosen[bar.key] = v)}
							/>
						</div>
						<button type="button" class="btn quiet" aria-disabled={flow.saving !== null || !to} onclick={() => give(bar, to)} data-testid="give-job">
							{#if to}Give to {people.find((p) => p.id === to)?.name.split(' ')[0] ?? 'them'}<span class="sr-only">: {bar.name}</span>{:else}Give<span class="sr-only"> {bar.name}</span>{/if}
						</button>
					</div>
				{:else if bar.canAssign}
					<p class="meta">Nobody is free for these days.</p>
				{/if}
			</li>
		{/each}
	</ul>
	{#if live.length > jobs.length}<p class="meta">And {live.length - jobs.length} more. Give some of these away first.</p>{/if}
	{#if ended > 0}<p class="meta">{ended === 1 ? '1 of these has' : `${ended} of these have`} ended already, so {ended === 1 ? 'it is' : 'they are'} not offered.</p>{/if}
	<FormMessage {message} {attempt} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Close</button>
	</div>
</Dialog>

<style>
	.jobs {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
		display: grid;
		gap: var(--space-4);
	}
	.jobs li + li {
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
	}
	p {
		margin: 0;
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.meta {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.lead {
		margin: 0 0 var(--space-4);
	}
	.give {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	.pick {
		flex: 1 1 14rem;
		min-width: 0;
	}
</style>
