/**
 * Frame maths for the players (D24), the TypeScript twin of `domain::media::Fps`. Both read the
 * cases in `crates/domain/tests/fixtures/frame_cases.json`, and the operations are written in
 * the same order as the Rust code, so the two give identical numbers.
 */

/** A frame rate as a reduced rational, as the API sends it (`{num, den}`). */
export interface Fps {
	num: number;
	den: number;
}

/**
 * The frame shown at a player's `mediaTime` (a frame's start time): `round(t × fps)`. Rounding,
 * not truncation, absorbs iOS reporting times rounded to the millisecond. Negative or
 * non-finite times are frame 0.
 */
export function frameFromMediaTime(t: number, fps: Fps): number {
	const f = (t * fps.num) / fps.den;
	return Number.isFinite(f) && f > 0 ? Math.round(f) : 0;
}

/** Where to seek to show `frame`: its centre, `(frame + 0.5) / fps`. */
export function seekTime(frame: number, fps: Fps): number {
	return ((frame + 0.5) * fps.den) / fps.num;
}

/** The whole frame rate, `round(fps)`, at least 1. */
export function roundedFps(fps: Fps): number {
	return Math.max(1, Math.floor((fps.num + Math.floor(fps.den / 2)) / fps.den));
}

/** GOP length of the proxies in frames: `max(1, round(fps / 2))`. */
export function gopFrames(fps: Fps): number {
	return Math.max(1, Math.floor((fps.num + fps.den) / (2 * fps.den)));
}

/** The proxies' track timescale: a multiple of the rate, so every frame is a whole number of ticks. */
export function trackTimescale(fps: Fps): { timescale: number; ticksPerFrame: number } {
	const factor = Math.ceil(10_000 / fps.num);
	return { timescale: fps.num * factor, ticksPerFrame: fps.den * factor };
}

/** `frame` as a whole frame inside `0 … frameCount − 1` (0 when there are no frames). */
export function clampFrame(frame: number, frameCount: number): number {
	if (!Number.isFinite(frame) || !(frameCount > 0)) return 0;
	return Math.min(Math.max(0, Math.round(frame)), Math.floor(frameCount) - 1);
}

/** Frame numbers dropped per minute in drop-frame timecode, or 0 (29.97 → 2, 59.94 → 4). */
function dropFrames(fps: Fps): number {
	if (fps.den !== 1001) return 0;
	if (fps.num === 30000) return 2;
	if (fps.num === 60000) return 4;
	return 0;
}

const two = (n: number) => String(n).padStart(2, '0');

/**
 * SMPTE timecode `HH:MM:SS:FF` of `frame`, counting at the rounded rate. For 29.97 and 59.94 it
 * is drop-frame (`HH:MM:SS;FF`): frame numbers 0 and 1 (0 to 3 at 59.94) are skipped at the start
 * of every minute except each tenth, so the timecode keeps up with the clock.
 */
export function timecode(frame: number, fps: Fps): string {
	const rate = roundedFps(fps);
	const drop = dropFrames(fps);
	let n = Math.max(0, Math.floor(frame));
	if (drop > 0) {
		const perTenMinutes = rate * 600 - drop * 9;
		const perMinute = rate * 60 - drop;
		const tens = Math.floor(n / perTenMinutes);
		const rest = n % perTenMinutes;
		n += drop * 9 * tens + (rest > drop ? drop * Math.floor((rest - drop) / perMinute) : 0);
	}
	const ff = n % rate;
	const ss = Math.floor(n / rate) % 60;
	const mm = Math.floor(n / (rate * 60)) % 60;
	const hh = Math.floor(n / (rate * 3600));
	return `${two(hh)}:${two(mm)}:${two(ss)}${drop > 0 ? ';' : ':'}${two(ff)}`;
}
