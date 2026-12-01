/**
 * Exact paused frames (D29). A browser's <video> may show a neighbouring frame after a seek
 * (decoders round, iOS reports millisecond times). While the player is paused or stepping, this
 * decodes frame N itself with WebCodecs, through Mediabunny over the signed proxy URL (ranged
 * reads), from the GOP's key frame forward, and paints it on a canvas over the <video>.
 *
 * Used only when `VideoDecoder` exists and accepts the track (`canDecode`, which asks
 * `VideoDecoder.isConfigSupported`); otherwise, and on any error or a decode slower than
 * 1.5 s, the native frame stays. Mediabunny is loaded on first use, so pages without video
 * never download it.
 *
 * Gate C-3: a frame is decoded offscreen and painted on the visible canvas only when its request
 * is still the latest one and it came back in time. An older or timed-out decode that finishes
 * late never paints over a newer frame (the readout would name one frame and show another).
 */
import { gopFrames, seekTime, type Fps } from './frames';

/** The longest a frame may take to decode before the native frame is kept. */
export const EXACT_TIMEOUT_MS = 1500;

/** The first frame of the GOP that frame `n` decodes from (the proxies' GOP is round(fps / 2)). */
export function gopStart(n: number, fps: Fps): number {
	const gop = gopFrames(fps);
	return Math.floor(Math.max(0, n) / gop) * gop;
}

/** A decoded frame, offscreen: what is painted once it is known to be wanted. */
export interface DecodedFrame {
	image: CanvasImageSource;
	width: number;
	height: number;
}

/** What the demuxer and decoder give (Mediabunny underneath; replaced in unit tests). */
export interface FrameSource {
	/** Whether this browser can decode the track. */
	canDecode(): Promise<boolean>;
	/** Decode the frame shown at `time` seconds, offscreen; null when there is none. */
	decode(time: number): Promise<DecodedFrame | null>;
	dispose(): void;
}

export interface ExactFrames {
	/** Paint frame `n`: true when the canvas now shows exactly it. */
	draw(n: number, canvas: HTMLCanvasElement): Promise<boolean>;
	/** Read from another URL (a refreshed manifest or another quality) from now on. */
	setUrl(url: string): void;
	dispose(): void;
}

export interface ExactDeps {
	load?: (url: string) => Promise<FrameSource>;
	/** Copy a decoded frame onto the visible canvas (replaced in unit tests). */
	paint?: (frame: DecodedFrame, canvas: HTMLCanvasElement) => boolean;
}

function paintCanvas(frame: DecodedFrame, canvas: HTMLCanvasElement): boolean {
	if (canvas.width !== frame.width) canvas.width = frame.width;
	if (canvas.height !== frame.height) canvas.height = frame.height;
	const g = canvas.getContext('2d');
	if (!g) return false;
	g.drawImage(frame.image, 0, 0);
	return true;
}

async function mediabunnySource(url: string): Promise<FrameSource> {
	const mb = await import('mediabunny');
	const input = new mb.Input({ source: new mb.UrlSource(url), formats: mb.ALL_FORMATS });
	try {
		const track = await input.getPrimaryVideoTrack();
		if (!track) throw new Error('no video track');
		// The sink decodes into canvases of its own (offscreen); the pool keeps the latest two,
		// and a decoded frame is painted at once, before a later decode can reuse its canvas.
		const sink = new mb.CanvasSink(track, { poolSize: 2 });
		return {
			canDecode: () => track.canDecode(),
			async decode(time) {
				const wrapped = await sink.getCanvas(time);
				if (!wrapped) return null;
				const source = wrapped.canvas;
				return { image: source, width: source.width, height: source.height };
			},
			dispose: () => input.dispose()
		};
	} catch (e) {
		input.dispose();
		throw e;
	}
}

const TIMED_OUT = Symbol('timed out');

function withTimeout<T>(p: Promise<T>, ms: number): Promise<T | typeof TIMED_OUT | null> {
	return new Promise((resolve) => {
		const t = setTimeout(() => resolve(TIMED_OUT), ms);
		p.then(
			(v) => {
				clearTimeout(t);
				resolve(v);
			},
			() => {
				clearTimeout(t);
				resolve(null);
			}
		);
	});
}

/** Exact frames for one video, or null when this browser cannot (or the file will not) decode. */
export async function createExactFrames(
	url: string,
	fps: Fps,
	frameCount: number,
	deps: ExactDeps = {}
): Promise<ExactFrames | null> {
	if (typeof globalThis.VideoDecoder === 'undefined') return null;
	const load = deps.load ?? mediabunnySource;
	const paint = deps.paint ?? paintCanvas;
	let source: FrameSource;
	try {
		source = await load(url);
		if (!(await source.canDecode())) {
			source.dispose();
			return null;
		}
	} catch {
		return null;
	}
	let current: Promise<FrameSource | null> = Promise.resolve(source);
	let disposed = false;
	let latest = 0;
	return {
		async draw(n, canvas) {
			if (disposed || !(n >= 0 && n < frameCount)) return false;
			const ticket = ++latest;
			const s = await current;
			if (!s || disposed) return false;
			const frame = await withTimeout(s.decode(seekTime(Math.round(n), fps)), EXACT_TIMEOUT_MS);
			// Too slow, failed, superseded by a newer request or disposed meanwhile: the visible
			// canvas is left as it is (the newer request, or the native frame, decides).
			if (frame === TIMED_OUT || frame === null || ticket !== latest || disposed) return false;
			return paint(frame, canvas);
		},
		setUrl(next) {
			if (disposed || next === url) return;
			url = next;
			const before = current;
			current = load(next).catch(() => null);
			void before.then((s) => s?.dispose());
		},
		dispose() {
			disposed = true;
			void current.then((s) => s?.dispose());
		}
	};
}
