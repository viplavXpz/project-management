<script lang="ts">
	/**
	 * The menu on every phone number (design §7.2): Call (or "Call from my phone"), WhatsApp on
	 * the main number, Copy number. Owner: lane A. Laid by the foundation (contract C6) with fixed
	 * props; until lane A builds the menu it shows the number as plain text.
	 */
	import type { PersonRef, PhoneRef } from '../types';

	let props: { person: PersonRef; phone: PhoneRef } = $props();
	const phone = $derived(props.phone);
</script>

<span class="number">{phone.e164}</span>
