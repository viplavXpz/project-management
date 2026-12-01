/** Notices and notification settings: the API contract's shapes (`npm run gen:api`). */
import type { components } from '$lib/api/schema';

export type NoticeItem = components['schemas']['NoticeItem'];
export type NoticePage = components['schemas']['NoticePage'];
export type NotifySettings = components['schemas']['NotifySettings'];
export type CategoryRow = components['schemas']['CategoryRow'];
export type CategoryKey = components['schemas']['Category'];
export type ChannelKey = 'email' | 'whatsapp';
