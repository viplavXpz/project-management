/**
 * Whether the screen is a phone's (under 768 px). `null` on the server and until the page is
 * running: draw both then and let CSS hide one, so nothing jumps; after that only the right one is
 * on the page (no field twice for a screen reader).
 */
export function usePhone(): { readonly phone: boolean | null } {
	let phone = $state<boolean | null>(null);
	$effect(() => {
		const q = window.matchMedia('(max-width: 767px)');
		const read = () => (phone = q.matches);
		read();
		q.addEventListener('change', read);
		return () => q.removeEventListener('change', read);
	});
	return {
		get phone() {
			return phone;
		}
	};
}
