<script lang="ts">
	// Owner: lane A. The person page (design §7.2): header, status, tabs that load when opened.
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import { onLive } from '$lib/live/connection.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import CallsTab from '$lib/sales/calls/CallsTab.svelte';
	import BookMeeting from '$lib/sales/google/BookMeeting.svelte';
	import EmailTab from '$lib/sales/google/EmailTab.svelte';
	import MeetingLine from '$lib/sales/google/MeetingLine.svelte';
	import MoveDialog from '$lib/sales/people/MoveDialog.svelte';
	import { canAssign, ownerText } from '$lib/sales/people/assign';
	import SendBrochure from '$lib/sales/google/SendBrochure.svelte';
	import WhatsAppTab from '$lib/sales/whatsapp/WhatsAppTab.svelte';
	import CompanyPeople from '$lib/sales/people/CompanyPeople.svelte';
	import { sdrText } from '$lib/sales/followups';
	import { localTime } from '$lib/sales/people/local-time';
	import NoteBox from '$lib/sales/people/NoteBox.svelte';
	import PersonHeader from '$lib/sales/people/PersonHeader.svelte';
	import StatusPicker from '$lib/sales/people/StatusPicker.svelte';
	import Timeline from '$lib/sales/people/Timeline.svelte';
	import { loadStatuses } from '$lib/sales/people/statuses';
	import type { TimelinePage, StatusDef } from '$lib/sales/people/types';

	let { data } = $props();
	provideMutator();

	const person = $derived(data.person);
	// ?tab= opens a section straight away (the phone menu's WhatsApp item sends ?tab=whatsapp).
	const OPENABLE = ['notes', 'calls', 'whatsapp', 'email', 'company'];
	const asked = page.url.searchParams.get('tab');
	let tab = $state(asked && OPENABLE.includes(asked) ? asked : 'notes');

	// Older timeline entries, fetched on request; a reload starts again from the newest.
	let older = $state<TimelinePage['items']>([]);
	let before = $state<string | null>(null);
	let loadingOlder = $state(false);
	$effect(() => {
		older = [];
		before = data.timeline.next_before;
	});
	const entries = $derived([...data.timeline.items, ...older]);

	async function showOlder() {
		if (!before || loadingOlder) return;
		loadingOlder = true;
		try {
			const res = await api(fetch, `/api/sales/people/${person.id}/timeline?limit=30&before=${encodeURIComponent(before)}`);
			if (res.ok) {
				const page = (await res.json()) as TimelinePage;
				older = [...older, ...page.items];
				before = page.next_before;
			}
		} finally {
			loadingOlder = false;
		}
	}

	let defs = $state<StatusDef[]>([]);
	onMount(() => {
		void loadStatuses(fetch).then((s) => (defs = s.statuses)).catch(() => {});
	});
	const label = $derived(defs.find((d) => d.code === person.status)?.label ?? person.status);

	// What a live hint about this person refetches is the page's own key (`depends` in the load).
	$effect(() => onLive(['sales_person'], () => void invalidate(`app:sales_person:${person.id}`)));

	// The lead sees who has the person and moves them by hand (design §9.2).
	const canSeeAll = $derived((data.me.sales_caps ?? []).includes('sales.see_all'));
	const canMove = $derived(canAssign(data.me));
	let moving = $state(false);

	// A meeting booked from the header redraws the meeting line straight away.
	let booked = $state(0);

	const when = $derived(person.follow_up_on ? rowDay(person.follow_up_on) : '');
	const meta = $derived(
		[
			person.job_title,
			person.company_name,
			person.location,
			canSeeAll ? `Owner: ${ownerText(person)}` : '',
			sdrText(person),
			person.time_zone && localTime(person.time_zone) ? `local time ${localTime(person.time_zone)}` : ''
		]
			.filter(Boolean)
			.join(' · ')
	);
	const tabs = $derived([
		{ value: 'notes', label: 'Notes' },
		{ value: 'calls', label: person.counts.calls ? `Calls ${person.counts.calls}` : 'Calls' },
		{ value: 'whatsapp', label: 'WhatsApp' },
		{ value: 'email', label: 'Email' },
		...(person.company_id
			? [{ value: 'company', label: `Company · ${person.colleagues.length + 1} ${person.colleagues.length === 0 ? 'person' : 'people'}` }]
			: [])
	]);
</script>

<svelte:head><title>{person.name} · Sales</title></svelte:head>

<PageHeader title={person.name} {meta} parent={{ label: 'People', href: '/sales/people' }}>
	{#snippet status()}
		<Status kind="neutral" text={when ? `${person.status} · follow up ${when}${person.follow_up_time ? ` ${person.follow_up_time.slice(0, 5)}` : ''}` : label} />
	{/snippet}
	{#snippet side()}
		<BookMeeting personId={person.id} onbooked={() => booked++} />
		<SendBrochure personId={person.id} />
		{#if canMove}
			<button type="button" class="btn quiet" onclick={() => (moving = true)} data-testid="person-move">Move to…</button>
		{/if}
	{/snippet}
</PageHeader>

{#if canMove}
	<MoveDialog bind:open={moving} title="Move {person.name}" personIds={[person.id]} />
{/if}

<PersonHeader {person} />

<div class="meetings">
	<MeetingLine
		personId={person.id}
		fromStatus={person.meeting_at ? { at: person.meeting_at, remarks: person.meeting_remarks } : null}
		version={booked}
	/>
</div>

<section class="status" aria-label="Status">
	<h2>Status</h2>
	<StatusPicker personId={person.id} current={person.status} companyId={person.company_id ?? null} />
</section>

<Tabs bind:value={tab} {tabs} label="Person sections">
	{#snippet panel(value)}
		{#if value === 'notes'}
			<NoteBox personId={person.id} />
			<Timeline items={entries} more={before !== null} onmore={showOlder} busy={loadingOlder} />
		{:else if value === 'calls'}
			<CallsTab personId={person.id} />
		{:else if value === 'whatsapp'}
			<WhatsAppTab personId={person.id} />
		{:else if value === 'email'}
			<EmailTab personId={person.id} />
		{:else if value === 'company' && person.company_id}
			<CompanyPeople people={person.colleagues} companyId={person.company_id} companyName={person.company_name ?? 'this company'} />
		{/if}
	{/snippet}
</Tabs>

<style>
	.meetings:not(:empty) {
		margin: 0 0 var(--space-4);
	}
	.status {
		margin-bottom: var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-strong);
	}
</style>
