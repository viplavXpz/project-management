<!--
	The first-sign-in WhatsApp notice (Plan 7 D6): tells a person with a phone number that updates
	also arrive on WhatsApp, and lets them turn that off at once. Either button records that the
	notice was shown; "Turn off WhatsApp" also opts them out. It shows once.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import { toast } from '$lib/ui/toast.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';

	let { phone, ondone }: { phone?: string; ondone: () => void } = $props();

	let busy = $state(false);
	let message = $state('');

	async function answer(whatsappOn: boolean) {
		if (busy) return;
		busy = true;
		message = '';
		try {
			const res = await sendJson(fetch, 'POST', '/api/me/notify/informed', { whatsapp_on: whatsappOn });
			if (res.status === 422 && !whatsappOn) {
				// Decisions recorded for you would reach you nowhere else (SPEC-2): it stays on.
				toast('WhatsApp stays on: it is the only way left to reach you about decisions the studio records for you. Turn email on in Notification settings to switch it off.');
				ondone();
				return;
			}
			if (!res.ok) throw new Error('informed');
			if (!whatsappOn) toast('WhatsApp is off. You can turn it back on in Notification settings.');
			ondone();
		} catch {
			message = 'We could not save that. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<section class="wa-notice" aria-labelledby="wa-notice-title" data-testid="whatsapp-notice">
	<div class="inner">
		<div class="text">
			<h2 id="wa-notice-title">Updates also come to your WhatsApp</h2>
			<p>
				We will send updates about your projects to {phone ?? 'your phone number'} on WhatsApp as well as by
				email. We only message you about your own projects. You can turn WhatsApp off here, or change what you
				hear about any time in <a href="/settings/notifications">Notification settings</a>.
			</p>
			<FormMessage {message} />
		</div>
		<div class="actions">
			<button type="button" class="btn" aria-disabled={busy} onclick={() => answer(true)}>Keep WhatsApp on</button>
			<button type="button" class="btn secondary" aria-disabled={busy} onclick={() => answer(false)}>
				Turn off WhatsApp
			</button>
		</div>
	</div>
</section>

<style>
	.wa-notice {
		background: var(--surface-2);
		border-bottom: 1px solid var(--border);
	}
	.inner {
		max-width: 72rem;
		margin: 0 auto;
		padding: var(--space-4);
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3) var(--space-5);
		align-items: center;
		justify-content: space-between;
	}
	.text {
		flex: 1 1 24rem;
		min-width: 0;
	}
	h2 {
		font-size: 1rem;
		margin: 0 0 var(--space-1);
	}
	p {
		margin: 0;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	@media (max-width: 480px) {
		.actions {
			width: 100%;
		}
		.actions .btn {
			flex: 1 1 100%;
		}
	}
</style>
