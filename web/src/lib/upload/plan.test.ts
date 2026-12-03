import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
	ANNOUNCE_STEPS,
	BRIEF_EXTENSIONS,
	MAX_FILE_BYTES,
	MAX_REVIEW_FILE_BYTES,
	MAX_PARTS_PER_REQUEST,
	PART_BYTES,
	RETRY_DELAYS_MS,
	batches,
	checkResume,
	createRate,
	fingerprintsMatch,
	isDuplicateSelection,
	isBusy,
	milestoneCrossed,
	partPlan,
	partRange,
	precheck,
	progressText,
	remainingParts,
	checkItemNames,
	hearsConnection,
	itemNameProblem,
	sentBytes,
	sequenceNames,
	transition,
	type Fingerprint,
	type UploadEvent,
	type UploadState
} from './plan';

const MIB = 1024 * 1024;
const GIB = 1024 * MIB;

/** A `pub const NAME: u64 = <expr>;` from the domain source, evaluated (digits, * and spaces only). */
function rustConst(source: string, name: string): number {
	const m = new RegExp(`pub const ${name}: \\w+ = ([0-9 *_]+);`).exec(source);
	if (!m) throw new Error(`${name} not found in media.rs`);
	return m[1]
		.replaceAll('_', '')
		.split('*')
		.map((s) => Number(s.trim()))
		.reduce((a, b) => a * b, 1);
}

describe('part_plan_matches_domain', () => {
	const media = readFileSync(
		fileURLToPath(new URL('../../../../crates/domain/src/media.rs', import.meta.url)),
		'utf8'
	);

	it('uses the domain constants', () => {
		expect(PART_BYTES).toBe(rustConst(media, 'PART_BYTES'));
		expect(MAX_FILE_BYTES).toBe(rustConst(media, 'MAX_FILE_BYTES'));
		expect(MAX_REVIEW_FILE_BYTES).toBe(rustConst(media, 'MAX_REVIEW_FILE_BYTES'));
		const batch = /pub const MAX_PARTS_PER_REQUEST: usize = (\d+);/.exec(media);
		expect(MAX_PARTS_PER_REQUEST).toBe(Number(batch?.[1]));
	});

	it('plans parts like domain::media::part_plan', () => {
		// The same cases as the Rust test `part_plan_and_check`.
		expect(partPlan(1)).toEqual({ partBytes: PART_BYTES, parts: 1 });
		expect(partPlan(16 * MIB).parts).toBe(1);
		expect(partPlan(16 * MIB + 1).parts).toBe(2);
		expect(partPlan(10 * GIB).parts).toBe(640);
		expect(partPlan(40 * MIB).parts).toBe(3);
		expect(partPlan(0).parts).toBe(1);
	});

	it('cuts byte ranges that the server check accepts', () => {
		const size = 40 * MIB;
		expect(partRange(1, size, PART_BYTES)).toEqual({ start: 0, end: 16 * MIB });
		expect(partRange(2, size, PART_BYTES)).toEqual({ start: 16 * MIB, end: 32 * MIB });
		expect(partRange(3, size, PART_BYTES)).toEqual({ start: 32 * MIB, end: 40 * MIB });
		// Every part but the last is exactly part_bytes and the sum is the size.
		const plan = partPlan(size);
		let total = 0;
		for (let n = 1; n <= plan.parts; n++) {
			const r = partRange(n, size, plan.partBytes);
			if (n < plan.parts) expect(r.end - r.start).toBe(PART_BYTES);
			total += r.end - r.start;
		}
		expect(total).toBe(size);
	});

	it('signs at most 50 parts per request, and resumes only the missing parts', () => {
		const all = remainingParts(640, []);
		expect(all).toHaveLength(640);
		const groups = batches(all, MAX_PARTS_PER_REQUEST);
		expect(groups).toHaveLength(13);
		expect(groups.every((g) => g.length <= 50)).toBe(true);
		expect(remainingParts(3, [1])).toEqual([2, 3]);
		expect(remainingParts(3, [3, 1, 2])).toEqual([]);
		// Numbers outside the plan are ignored.
		expect(remainingParts(3, [0, 4, 2])).toEqual([1, 3]);
		expect(sentBytes([1, 3], 40 * MIB, PART_BYTES)).toBe(24 * MIB);
	});

	it('retries a part six times at 1, 2, 4, 8, 16 and 32 seconds', () => {
		expect(RETRY_DELAYS_MS).toEqual([1000, 2000, 4000, 8000, 16000, 32000]);
	});
});

describe('state_machine_transitions', () => {
	const go = (from: UploadState, ...events: UploadEvent[]) =>
		events.reduce<UploadState | null>((s, e) => (s ? transition(s, e) : null), from);

	it('runs the happy path', () => {
		expect(go('queued', 'start')).toBe('uploading');
		expect(go('uploading', 'ready_to_complete')).toBe('completing');
		expect(go('uploading', 'parts_sent', 'ready_to_complete', 'completed', 'processed')).toBe('ready');
	});

	it('waits for the hash when the parts finish first', () => {
		expect(go('uploading', 'parts_sent')).toBe('hashing');
		expect(go('hashing', 'ready_to_complete')).toBe('completing');
	});

	it('pauses and resumes', () => {
		expect(go('uploading', 'pause')).toBe('paused');
		expect(go('hashing', 'pause')).toBe('paused');
		expect(go('paused', 'resume')).toBe('uploading');
		expect(go('offline', 'pause')).toBe('paused');
		// Coming back online does not undo a pause the person chose.
		expect(go('paused', 'online')).toBe(null);
	});

	it('goes offline and recovers', () => {
		expect(go('uploading', 'offline')).toBe('offline');
		expect(go('offline', 'online')).toBe('uploading');
		expect(go('hashing', 'offline')).toBe('hashing');
	});

	it('fails from any working state and can retry from failed', () => {
		for (const s of ['queued', 'uploading', 'hashing', 'paused', 'offline', 'completing', 'processing'] as const) {
			expect(go(s, 'error'), s).toBe('failed');
		}
		expect(go('failed', 'resume')).toBe('uploading');
	});

	it('refuses transitions that make no sense', () => {
		expect(go('ready', 'start')).toBe(null);
		expect(go('ready', 'error')).toBe(null);
		expect(go('completing', 'pause')).toBe(null);
		expect(go('processing', 'pause')).toBe(null);
		expect(go('queued', 'completed')).toBe(null);
		expect(go('paused', 'ready_to_complete')).toBe(null);
	});

	it('knows which states keep the tab busy', () => {
		expect(isBusy('uploading')).toBe(true);
		expect(isBusy('hashing')).toBe(true);
		expect(isBusy('completing')).toBe(true);
		expect(isBusy('offline')).toBe(true);
		expect(isBusy('queued')).toBe(true);
		expect(isBusy('paused')).toBe(false);
		expect(isBusy('processing')).toBe(false);
		expect(isBusy('ready')).toBe(false);
		expect(isBusy('failed')).toBe(false);
	});
});

describe('fingerprint_mismatch_refuses_resume', () => {
	const fp: Fingerprint = { name: 'hero.mov', size: 4_400_000_000, lastModified: 1_700_000_000_000, headSha256: 'ab'.repeat(32) };
	const server = { original_name: 'hero.mov', size: 4_400_000_000 };

	it('accepts the same file', () => {
		expect(fingerprintsMatch(fp, { ...fp })).toBe(true);
		expect(checkResume(fp, server, { ...fp })).toBe('ok');
	});

	it('resumes after the file was copied (a new modified date), MEDIA-9', () => {
		const copied = { ...fp, lastModified: fp.lastModified + 86_400_000 };
		expect(fingerprintsMatch(fp, copied)).toBe(true);
		expect(checkResume(fp, server, copied)).toBe('ok');
	});

	it('refuses a file that differs in name, size or first megabyte', () => {
		for (const other of [
			{ ...fp, name: 'hero2.mov' },
			{ ...fp, size: fp.size + 1 },
			{ ...fp, headSha256: 'cd'.repeat(32) }
		]) {
			expect(fingerprintsMatch(fp, other)).toBe(false);
			expect(checkResume(fp, server, other)).toBe('different_file');
		}
	});

	it('without a saved fingerprint (another browser), checks the name and size the server knows', () => {
		expect(checkResume(null, server, fp)).toBe('ok');
		expect(checkResume(null, server, { ...fp, name: 'other.mov' })).toBe('different_file');
		expect(checkResume(null, server, { ...fp, size: 5 })).toBe('different_file');
	});

	it('refuses a saved fingerprint that does not belong to the server session', () => {
		expect(checkResume(fp, { original_name: 'x.mov', size: fp.size }, fp)).toBe('different_file');
	});
});

describe('checks before anything is sent', () => {
	it('uses the domain codes for empty, too large and unsupported files', () => {
		expect(precheck('review', 'hero.mov', 0)).toBe('empty_file');
		expect(precheck('review', 'hero.mov', MAX_REVIEW_FILE_BYTES + 1)).toBe('file_too_large');
		expect(precheck('review', 'hero.mov', MAX_REVIEW_FILE_BYTES)).toBe(null);
		expect(precheck('final', 'hero.mov', MAX_REVIEW_FILE_BYTES + 1)).toBe(null);
		expect(precheck('final', 'hero.mov', MAX_FILE_BYTES)).toBe(null);
		expect(precheck('final', 'hero.mov', MAX_FILE_BYTES + 1)).toBe('file_too_large');
		expect(precheck('brief', 'refs.pdf', MAX_REVIEW_FILE_BYTES + 1)).toBe('brief_too_large');
		expect(precheck('review', 'brief.pdf', 10)).toBe('unsupported_type');
		expect(precheck('brief', 'brief.pdf', 10)).toBe(null);
		expect(precheck('brief', 'BRIEF.DOCX', 10)).toBe(null);
		expect(precheck('final', 'x.exr.txt', 10)).toBe('unsupported_type');
		expect(precheck('review', 'noext', 10)).toBe('unsupported_type');
		expect(precheck('brief', 'setup.exe', 10)).toBe('unsupported_type');
	});

	it('lists the same brief extensions as the domain', () => {
		const media = readFileSync(
			fileURLToPath(new URL('../../../../crates/domain/src/media.rs', import.meta.url)),
			'utf8'
		);
		const block = /const BRIEF_OTHER_EXTENSIONS: &\[&str\] = &\[([\s\S]*?)\];/.exec(media)?.[1] ?? '';
		const domain = [...block.replace(/\/\/[^\n]*/g, '').matchAll(/"([^"]+)"/g)].map((m) => m[1]);
		expect(domain.length).toBeGreaterThan(20);
		expect([...BRIEF_EXTENSIONS].sort()).toEqual(['pdf', ...domain].sort());
	});

});

describe('item names (P-1, P-5): never from the file name', () => {
	it('numbers a sequence after the names the milestone already has', () => {
		expect(sequenceNames('Still', 3, [])).toEqual(['Still 01', 'Still 02', 'Still 03']);
		expect(sequenceNames('Still', 2, ['still 07', 'Still 03', 'Hero'])).toEqual(['Still 08', 'Still 09']);
		expect(sequenceNames('Still', 100, [])[99]).toBe('Still 100');
		expect(sequenceNames('Still', 100, [])[0]).toBe('Still 001');
		expect(sequenceNames('  Shot  A ', 1, ['Shot A 4'])).toEqual(['Shot A 05']);
		// A base with regex characters is matched literally.
		expect(sequenceNames('A+B', 1, ['A+B 02', 'AAB 09'])).toEqual(['A+B 03']);
		expect(sequenceNames('', 3, [])).toEqual([]);
	});

	it('refuses long, multi-line, duplicate and already-held names, and allows empty when optional', () => {
		expect(itemNameProblem('', true)).toBeNull();
		expect(itemNameProblem('  ', false)).toMatch(/Enter a name/);
		expect(itemNameProblem('a'.repeat(81), true)).toMatch(/80 characters/);
		expect(itemNameProblem('a'.repeat(80), true)).toBeNull();
		expect(itemNameProblem('two\nlines', true)).toMatch(/one line/);
		expect(checkItemNames(['Still 01', 'still 01 ', '', 'Hero'], ['HERO'], true)).toEqual([
			null,
			expect.stringMatching(/Two files/),
			null,
			expect.stringMatching(/already has an item/)
		]);
		expect(checkItemNames(['', ''], [], true)).toEqual([null, null]);
		expect(checkItemNames([''], [], false)).toEqual([expect.stringMatching(/Enter a name/)]);
	});

	it('tells paused rows about the connection too (F-4)', () => {
		expect(hearsConnection('paused')).toBe(true);
		expect(hearsConnection('uploading')).toBe(true);
		expect(hearsConnection('offline')).toBe(true);
		expect(hearsConnection('hashing')).toBe(true);
		expect(hearsConnection('ready')).toBe(false);
		expect(hearsConnection('queued')).toBe(false);
	});
});

describe('progress text and announcements', () => {
	it('reads like "1.2 GB of 4.4 GB · about 6 min left"', () => {
		expect(progressText(1.2 * GIB, 4.4 * GIB, 370)).toBe('1.2 GB of 4.4 GB · about 6 min left');
		expect(progressText(0, 40 * MIB, undefined)).toBe('0 bytes of 40 MB');
	});

	it('announces each quarter once', () => {
		expect(ANNOUNCE_STEPS).toEqual([25, 50, 75]);
		expect(milestoneCrossed(0, 0.1)).toBe(null);
		expect(milestoneCrossed(0.2, 0.3)).toBe(25);
		expect(milestoneCrossed(0.3, 0.4)).toBe(null);
		// A jump over two quarters announces the highest.
		expect(milestoneCrossed(0.1, 0.8)).toBe(75);
		// 100 % is the completion announcement, not a quarter.
		expect(milestoneCrossed(0.8, 1)).toBe(null);
	});

	it('estimates time left from a smoothed rate', () => {
		const rate = createRate();
		expect(rate.eta(0, 100)).toBeUndefined();
		rate.sample(0, 0);
		rate.sample(10 * MIB, 1000); // 10 MiB/s
		expect(rate.eta(10 * MIB, 110 * MIB)).toBeCloseTo(10, 0);
		// After a pause the clock restarts, so the idle time does not drag the rate down.
		rate.reset();
		rate.sample(10 * MIB, 60_000);
		rate.sample(20 * MIB, 61_000);
		expect(rate.eta(20 * MIB, 120 * MIB)).toBeCloseTo(10, 0);
	});
});

describe('isDuplicateSelection (MEDIA-15)', () => {
	const queue = [
		{ name: 'a.mov', size: 10, state: 'uploading' as const },
		{ name: 'b.mov', size: 20, state: 'failed' as const }
	];
	it('flags the same name and size already in the list', () => {
		expect(isDuplicateSelection({ name: 'a.mov', size: 10 }, queue)).toBe(true);
	});
	it('lets a failed one be tried again, and different files through', () => {
		expect(isDuplicateSelection({ name: 'b.mov', size: 20 }, queue)).toBe(false);
		expect(isDuplicateSelection({ name: 'a.mov', size: 11 }, queue)).toBe(false);
		expect(isDuplicateSelection({ name: 'c.mov', size: 10 }, queue)).toBe(false);
	});
	it('keeps two renders of one name and size from different folders apart by their date', () => {
		const frames = [{ name: '0001.tif', size: 10, lastModified: 1000, state: 'uploading' as const }];
		expect(isDuplicateSelection({ name: '0001.tif', size: 10, lastModified: 2000 }, frames)).toBe(false);
		expect(isDuplicateSelection({ name: '0001.tif', size: 10, lastModified: 1000 }, frames)).toBe(true);
	});
});
