import { describe, expect, it } from 'vitest';
import { missingLine } from './calling-missing';

describe('missingLine', () => {
	it('names_only_the_missing_settings_in_order', () => {
		expect(missingLine(['EXOTEL_VOIP_API_KEY', 'EXOTEL_VOIP_APP_ID'])).toBe('Missing on the server: EXOTEL_VOIP_API_KEY, EXOTEL_VOIP_APP_ID');
	});
	it('names_the_sip_key_when_it_is_missing', () => {
		expect(missingLine(['EXOTEL_VOIP_WEBHOOK_KEY', 'EXOTEL_VOIP_SIP_KEY'])).toBe(
			'Missing on the server: EXOTEL_VOIP_WEBHOOK_KEY, EXOTEL_VOIP_SIP_KEY'
		);
	});
	it('is_empty_when_calling_is_set_up_or_the_server_does_not_say', () => {
		expect(missingLine([])).toBe('');
		expect(missingLine(undefined)).toBe('');
	});
});
