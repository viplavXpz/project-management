<!--
	Notification settings (Plan 7 D5, D6, D9): which categories reach the person by email and
	WhatsApp (switches; Email for Reviews, and so on), the WhatsApp master switch, the time zone,
	what happens at night, and a test message. Every switch saves at once. Admin alerts are listed
	without switches: they cannot be turned off. "Choose topics" opens the table; at phone width
	it becomes one block per topic.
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

	let { settings, readOnly = false }: { settings: NotifySettings; readOnly?: boolean } = $props();

	const m = useMutator();
	let message = $state('');
	let attempt = $state(0);
	let topics = $state(false);

	const detected = detectTimeZone();
	const zone = $derived(canonicalZone(settings.time_zone.tz));
	const zones = $derived(zoneOptions(zone, detected));
	/** Email reaches this person: an address, and mail to it has not stopped (bounces). */
	const emailOn = $derived(!!settings.email.address && !settings.email.suppressed);
	const channels: ChannelKey[] = ['email', 'whatsapp'];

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
					<label for="email-switch" class="name">Email</label>
					<span class="detail">{settings.email.address ?? 'No address on your account'}</span>
				</div>
				<!-- On only when there is an address that mail reaches; it cannot be switched off here. -->
				<input id="email-switch" type="checkbox" role="switch" class="switch" checked={emailOn} disabled aria-describedby={emailOn ? 'email-always' : settings.email.suppressed ? 'email-stopped' : undefined} />
			</li>
			<li>
				<div class="what">
					<label for="wa-switch" class="name">WhatsApp</label>
					<span class="detail">{settings.whatsapp.phone ? `ends in ${settings.whatsapp.phone.slice(-4)}` : ''}</span>
				</div>
				<input
					id="wa-switch"
					type="checkbox"
					role="switch"
					class="switch"
					checked={settings.whatsapp.on && settings.whatsapp.available}
					disabled={!settings.whatsapp.available || readOnly}
					onchange={(e) => setWhatsapp(e.currentTarget)}
					aria-describedby={!settings.whatsapp.available || !settings.whatsapp.on || settings.whatsapp.unreachable || settings.whatsapp.opted_out_by_reply ? 'wa-status' : undefined}
				/>
			</li>
		</ul>
		{#if emailOn}<p id="email-always" class="note">Email is always on: sign-in codes and alerts use it.</p>{/if}
		<!-- Only when something is off: the sentence says what, and why. -->
		{#if !settings.whatsapp.available || !settings.whatsapp.on || settings.whatsapp.unreachable || settings.whatsapp.opted_out_by_reply}
			<p id="wa-status" class="note">{whatsappStatus(settings)}</p>
		{/if}
		{#if settings.email.suppressed}<p id="email-stopped" class="note warn">{emailStatus(settings)}</p>{/if}
		{#if outsideSentence(settings)}
			<p class="note" role="status" data-testid="sending-off">{outsideSentence(settings)}</p>
		{:else if !settings.reachable}
			<p class="note warn" role="status">
				Right now nothing can reach you outside the portal. You will still see everything in your notifications here.
			</p>
		{/if}
		<FormMessage {message} {attempt} />
		<p class="topics">
			<button type="button" class="btn quiet" aria-expanded={topics} aria-controls="topics" onclick={() => (topics = !topics)}>
				{topics ? 'Hide topics' : 'Choose topics'}
			</button>
		</p>
	</section>

	{#if topics}
		<section id="topics" aria-labelledby="what">
			<h2 id="what" class="label">What you hear about</h2>
			<p class="note first">Everything is on until you turn it off. Notifications in the portal are always kept.</p>
			<table class="prefs">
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
										{#if sw}
											<input
												type="checkbox"
												role="switch"
												class="switch"
												checked={sw.on}
												disabled={sw.disabled || readOnly}
												aria-label={switchLabel(ch, row.key)}
												aria-describedby={sw.reason ? `why-${row.key}-${ch}` : undefined}
												onchange={(e) => setPref(row, ch, e.currentTarget)}
											/>
											{#if sw.reason}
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
	{/if}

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
			Quiet hours: 9 pm – 9 am (your time). Messages created then wait until 9 am. Sign-in codes and system alerts are never held.
		</p>
	</section>

	<section aria-labelledby="test">
		<h2 id="test" class="label">Try it</h2>
		<p class="note first" data-testid="test-intro">{testIntro(settings)}</p>
		<button type="button" class="btn quiet" aria-disabled={m.busy || readOnly} onclick={() => !readOnly && sendTest()}>
			Send me a test message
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
		border-bottom: 1px solid var(--border);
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
	.detail {
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.topics {
		margin: var(--space-3) 0 0;
	}
	.prefs {
		width: 100%;
		border-collapse: collapse;
	}
	.prefs th,
	.prefs td {
		text-align: left;
		vertical-align: top;
		padding: var(--space-3) var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.prefs thead th {
		color: var(--text-2);
		font: var(--t-label);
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
	/* A switch: a checkbox drawn as a track with a knob; the position and a word, not colour
	   alone, say whether it is on (screen readers read "on" / "off" from the role). */
	.switch {
		appearance: none;
		-webkit-appearance: none;
		position: relative;
		flex: none;
		width: 48px;
		height: 28px;
		margin: 8px 0;
		border-radius: 14px;
		background: var(--surface-3);
		border: 2px solid var(--control-line);
		cursor: pointer;
		transition: background-color var(--fast);
	}
	.switch::after {
		content: '';
		position: absolute;
		top: 2px;
		left: 2px;
		width: 20px;
		height: 20px;
		border-radius: 50%;
		background: var(--text-2);
		transition: transform var(--fast);
	}
	.switch:checked {
		background: var(--text-strong);
		border-color: var(--text-strong);
	}
	.switch:checked::after {
		transform: translateX(20px);
		background: var(--bg);
	}
	.switch:disabled {
		opacity: 0.55;
		cursor: not-allowed;
	}
	/* Phone width: one block per topic, switches beside their channel names. */
	@media (max-width: 767px) {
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
			border-bottom: none;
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
