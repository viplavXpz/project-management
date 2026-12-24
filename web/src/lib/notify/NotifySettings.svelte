<!--
	Notification settings (Plan 7 D5, D6, D9): which categories reach the person by email and
	WhatsApp (switches; Email for Reviews, and so on), the WhatsApp master switch, the time zone,
	what happens at night, and a test message. Every switch saves at once. Admin alerts are listed
	without switches: they cannot be turned off. The topics stand on the page ("What to tell me
	about"), not behind a button; at phone width they become one block per topic.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { CATEGORIES, CHANNEL_LABEL, switchLabel } from './labels';
	import {
		emailStatus,
		outsideSentence,
		switchState,
		testDone,
		testIntro,
		visibleCategories,
		whatsappStatus
	} from './prefs';
	import { canonicalZone, detectTimeZone, zoneOptions } from './timezone';
	import type { CategoryRow, ChannelKey, NotifySettings } from './types';

	let { settings, readOnly = false, client = false }: {
		settings: NotifySettings;
		readOnly?: boolean;
		/** A client has no Admin: the missing-number sentence points to their contact at the studio. */
		client?: boolean;
	} = $props();

	const m = useMutator();
	let message = $state('');
	let attempt = $state(0);

	const detected = detectTimeZone();
	const zone = $derived(canonicalZone(settings.time_zone.tz));
	const zones = $derived(zoneOptions(zone, detected));
	/** Email reaches this person: an address, and mail to it has not stopped (bounces). */
	const emailOn = $derived(!!settings.email.address && !settings.email.suppressed);
	const channels: ChannelKey[] = ['email', 'whatsapp'];
	/** Only when something is off: the sentence says what, and why. */
	const waWhy = $derived(!settings.whatsapp.available || !settings.whatsapp.on || settings.whatsapp.unreachable || settings.whatsapp.opted_out_by_reply);

	// One at a time, in order: a second switch clicked while the first is still saving waits its
	// turn instead of being dropped.
	let queue: Promise<void> = Promise.resolve();
	function run(call: () => Promise<Response>, done: string, revert?: () => void): Promise<void> {
		queue = queue.then(() => runNow(call, done, revert));
		return queue;
	}

	async function runNow(call: () => Promise<Response>, done: string, revert?: () => void) {
		message = '';
		const result = await m.run(call, { done });
		message = messageOf(result);
		if (result.status !== 'ok') revert?.();
		if (message) attempt++;
	}

	function setPref(row: CategoryRow, channel: ChannelKey, el: HTMLInputElement) {
		const on = el.checked;
		void run(
			() => sendJson(fetch, 'PUT', '/api/me/notify/prefs', { category: row.key, channel, on }),
			'Saved',
			() => (el.checked = !on)
		);
	}

	function setWhatsapp(el: HTMLInputElement) {
		const on = el.checked;
		void run(
			() => sendJson(fetch, 'PUT', '/api/me/notify/whatsapp', { on }),
			on ? 'WhatsApp is on' : 'WhatsApp is off',
			() => (el.checked = !on)
		);
	}

	/** Bumped to draw the time zone list afresh when a choice was not kept. */
	let zoneDraw = $state(0);

	function setZone(tz: string) {
		if (!tz || tz === zone) return;
		void run(
			() => sendJson(fetch, 'PUT', '/api/me/time-zone', { tz, source: 'manual' }),
			'Time zone saved',
			() => zoneDraw++
		);
	}

	function sendTest() {
		void run(() => sendJson(fetch, 'POST', '/api/me/notify/test'), testDone(settings));
	}
</script>

<div class="settings">
	<section aria-labelledby="how">
		<h2 id="how" class="label">Send me messages by</h2>
		<ul class="ways">
			<li>
				<div class="what">
					<span class="name" id="email-name">Email</span>
					<span class="detail">{settings.email.address ?? 'No address on your account'}</span>
					{#if emailOn}<span id="email-note" class="detail why">Sign-in codes and alerts use email, so it cannot be turned off.</span>{/if}
				</div>
				<!-- It cannot be switched off here: the words say so, not a switch that does nothing. -->
				<span class="always" id="email-state" data-testid="email-always">{emailOn ? 'Always on' : 'Not reaching you'}</span>
			</li>
			<li>
				<div class="what">
					<label for="wa-switch" class="name">WhatsApp</label>
					<span class="detail">{settings.whatsapp.phone ? `ends in ${settings.whatsapp.phone.slice(-4)}` : ''}</span>
					<!-- The reason stands right under the switch it explains. -->
					{#if waWhy}
						<span id="wa-status" class="detail why" data-testid="wa-status">{whatsappStatus(settings)}{#if !settings.whatsapp.phone}{' '}{client ? 'Ask your contact at the studio to add your phone number.' : 'Ask an Admin to add your phone number.'}{/if}</span>
					{/if}
				</div>
				<span class="state" id="wa-state" aria-hidden="true">{settings.whatsapp.on && settings.whatsapp.available ? 'On' : 'Off'}</span>
				<input
					id="wa-switch"
					type="checkbox"
					role="switch"
					class="switch"
					checked={settings.whatsapp.on && settings.whatsapp.available}
					disabled={!settings.whatsapp.available || readOnly}
					onchange={(e) => setWhatsapp(e.currentTarget)}
					aria-describedby={waWhy ? 'wa-status' : undefined}
				/>
			</li>
		</ul>
		{#if settings.email.suppressed}<p id="email-stopped" class="note warn">{emailStatus(settings)}</p>{/if}
		{#if outsideSentence(settings)}
			<p class="note" role="status" data-testid="sending-off">{outsideSentence(settings)}</p>
		{:else if !settings.reachable}
			<p class="note warn" role="status">
				Right now nothing can reach you outside the portal. You will still see everything in your notifications here.
			</p>
		{/if}
		<FormMessage {message} {attempt} />
	</section>

	<section id="topics" aria-labelledby="what">
			<h2 id="what" class="label">What to tell me about</h2>
			<p class="note first">Everything is on until you turn it off. Notifications in the portal are always kept.</p>
			<table class="prefs data">
				<caption class="sr-only">Which notifications reach you by email and by WhatsApp</caption>
				<thead>
					<tr>
						<th scope="col">Notification</th>
						{#each channels as ch (ch)}
							<th scope="col">{CHANNEL_LABEL[ch]}</th>
						{/each}
					</tr>
				</thead>
				<tbody>
					{#each visibleCategories(settings.categories) as row (row.key)}
						<tr data-category={row.key}>
							<th scope="row">
								<span class="name">{CATEGORIES[row.key].label}</span>
								<span class="desc">{CATEGORIES[row.key].description}</span>
							</th>
							{#if row.always_on}
								<td class="always" colspan="2">Always sent</td>
							{:else}
								{#each channels as ch (ch)}
									{@const sw = switchState(row, ch, settings)}
									<td data-channel={ch}>
										<span class="cell-label" aria-hidden="true">{CHANNEL_LABEL[ch]}</span>
										{#if sw && sw.on && sw.disabled}
											<!-- Locked on: the words say so, not a greyed switch that reads as off (UX review 11.8). -->
											<span class="locked" aria-describedby={sw.reason ? `why-${row.key}-${ch}` : undefined}>Always on</span>
											{#if sw.reason}<span class="reason" id={`why-${row.key}-${ch}`}>{sw.reason}</span>{/if}
										{:else if sw}
											<input
												type="checkbox"
												role="switch"
												class="switch"
												checked={sw.on}
												disabled={sw.disabled || readOnly}
												aria-label={switchLabel(ch, row.key)}
												aria-describedby={ch === 'whatsapp' && !settings.whatsapp.available ? 'wa-status' : sw.reason ? `why-${row.key}-${ch}` : undefined}
												onchange={(e) => setPref(row, ch, e.currentTarget)}
											/>
											<!-- No number: said once, under the WhatsApp line above, not on every row (UX review 11.8). -->
											{#if sw.reason && !(ch === 'whatsapp' && !settings.whatsapp.available)}
												<span class="reason" id={`why-${row.key}-${ch}`}>{sw.reason}</span>
											{/if}
										{:else}
											<span class="none">Not used</span>
										{/if}
									</td>
								{/each}
							{/if}
						</tr>
					{/each}
				</tbody>
			</table>
		</section>

	<section aria-labelledby="when">
		<h2 id="when" class="label">When we send</h2>
		<Field label="Your time zone" width="full" hint={settings.time_zone.source === 'default' && detected !== zone ? 'We have not seen your time zone yet, so we use India time (IST).' : settings.time_zone.source === 'manual' ? 'You chose this time zone.' : 'Taken from your browser. Choose another one to keep it.'}>
			{#snippet children(a)}
				{#key zoneDraw}
					<Select value={zone} disabled={readOnly} options={zones} onValueChange={setZone} {...a.kit} />
				{/key}
			{/snippet}
		</Field>
		<p class="note" data-testid="quiet-hours">
			Quiet hours are fixed: 21:00 to 09:00, your time. Messages created then wait until 09:00. Sign-in codes and system alerts are never held.
		</p>
	</section>

	<section aria-labelledby="test">
		<h2 id="test" class="label">Try it</h2>
		<p class="note first" data-testid="test-intro">{testIntro(settings)}</p>
		<button type="button" class="btn quiet" aria-disabled={m.busy || readOnly} onclick={() => !readOnly && sendTest()}>
			Send a test to my email
		</button>
	</section>
</div>

<style>
	.settings {
		display: grid;
		gap: var(--space-6);
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.note {
		margin: var(--space-3) 0 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.note.first {
		margin-top: 0;
		margin-bottom: var(--space-3);
	}
	.warn {
		color: var(--danger);
	}
	.ways {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.ways li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: var(--row);
		/* The words stand clear of the lines between the rows (UI audit 23 Dec, 58). */
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	/* "Always on" ends where WhatsApp's "On"/"Off" ends, left of the switch's place: one column of
	   states. */
	.ways li > .always {
		margin-inline-end: calc(48px + var(--space-4));
	}
	.ways li:first-child {
		border-top: 1px solid var(--border);
	}
	.what {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-2);
		min-width: 0;
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.always {
		font: var(--t-label);
		color: var(--text-strong);
		white-space: nowrap;
	}
	.why {
		flex-basis: 100%;
	}
	.state {
		margin-inline-start: auto;
		font: var(--t-label);
		color: var(--text-strong);
		/* "Off" never breaks into "O / ff" (UX review 11.8). */
		white-space: nowrap;
		flex: none;
	}
	.locked {
		font: var(--t-label);
		color: var(--text-strong);
		white-space: nowrap;
	}
	.detail {
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.prefs th,
	.prefs td {
		vertical-align: top;
		padding: var(--space-3) var(--space-2);
	}
	.prefs tbody th {
		font-weight: 400;
		color: var(--text);
	}
	.prefs tbody th .name {
		display: block;
	}
	.desc {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.cell-label {
		display: none;
	}
	.reason,
	.none {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
		margin-top: var(--space-1);
		max-width: 16rem;
	}
	.always {
		color: var(--text-2);
	}
	/* Phone width: "Always on" goes under the email line, not beside it; one block per topic. */
	@media (max-width: 767px) {
		.ways li:has(#email-state) {
			flex-direction: column;
			align-items: flex-start;
			gap: var(--space-1);
			padding: var(--space-2) 0;
		}
		.ways li > .always {
			margin-inline-end: 0;
		}
		.prefs,
		.prefs tbody,
		.prefs tr,
		.prefs th,
		.prefs td {
			display: block;
		}
		.prefs thead {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.prefs tr {
			padding: var(--space-3) 0;
			border-bottom: 1px solid var(--border);
		}
		.prefs th,
		.prefs td {
			border-top: 0;
			padding: var(--space-1) 0;
		}
		.prefs td[data-channel] {
			display: grid;
			grid-template-columns: 1fr auto;
			align-items: center;
			column-gap: var(--space-3);
		}
		.cell-label {
			display: block;
			grid-column: 1;
			color: var(--text);
		}
		.prefs td[data-channel] .switch {
			grid-column: 2;
		}
		.prefs td[data-channel] .reason,
		.prefs td[data-channel] .none {
			grid-column: 1 / -1;
			max-width: none;
		}
		.prefs td[data-channel] .none {
			grid-column: 2;
			margin: 0;
		}
	}
</style>
