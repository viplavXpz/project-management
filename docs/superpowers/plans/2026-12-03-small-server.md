# Small Server Implementation Plan

> **For agentic workers:** implement task by task, test first. Spec = the owner's words of 3 Dec 2026, below.

**Goal:** the whole product runs smoothly on ONE server with 2 vCPU, 8 GB RAM and an 80 GB SSD.

**Owner, 3 Dec 2026:** "lets target it run super smooth on 8gb ram server 2vps and 80gb ssd server once all the changes are done this is the server we will deploy on, we dont care about the video conversions and stuff, and if they are super slow either, we are find with serving just 1080p video on phone and pc both and drop support for formats that require too much processing power, or just make their processing slow". Earlier: "we dont send 4k videos to clients anyways, we just send previews quality to client for reviews".

## Global Constraints
- "Smooth" is the website, API, database, uploads, playback and comments. Media processing may be slow; it must never slow the site or fill the disk.
- These values become the defaults in `deploy/docker-compose.yml`, still overridable by environment. Memory ceilings together at most 7.2 GB.
- Comments land on the exact frame as today: CFR, no B-frames, closed GOP, no edit list, metadata stripped. Security limits of the tools, verification, watermark and file checks stay.
- Files already processed keep playing: a version with 720p and 2160p copies still opens. No data migration of media.
- Finals (delivery files) keep their 10 GB limit: they are only streamed and hashed, never converted.

## Task S1: one 1080p copy, made cheaply
**Files:** `crates/domain/src/media.rs` (`video_ladder`, `tool_timeout`), `crates/worker/src/pipelines/video.rs`, the 4K project setting (API route stays and answers as before for old callers, but has no effect; the control leaves the screens), the player's quality choice in `web/src/lib/media`.
- [ ] `video_ladder(w, h)` answers exactly one step: short edge 1080, or the source's own even short edge when smaller. Stored as `Video1080` when it is 1080, else `Video720` (so players need no new kind). Preset `veryfast`, crf 21, maxrate 5M, bufsize 10M.
- [ ] Time limit for video: `15 min + 25 x duration` (a slow vCPU with a 4K ProRes source), for images, EXR, PSD and GLB: 60 min. The job lease and heartbeat already cover long jobs: prove it with a test, or fix it.
- [ ] The player offers a quality choice only when there is more than one copy; a phone gets the 1080 copy when there is no 720 one. Poster, sprite and frame stepping unchanged.
## Task S2: what is accepted for review
**Files:** `crates/domain/src/media.rs` (limits), upload routes, upload messages in web.
- [ ] Review originals (video, image, model): at most 2 GiB per file, `422 file_too_large` before any byte is sent; the message says `This file is over 2 GB. Upload a 1080p preview, or add it as a final file.` Finals: 10 GiB as today. Briefs: as today if already smaller, else 2 GiB.
- [ ] EXR, PSD, TIFF, ProRes, 4K sources and GLB stay accepted and are processed slowly. What does not fit the worker's memory is refused with the existing plain words (`image_too_large`): check the pixel cap at a 1.5 GB limit and that the message names a way out.
- [ ] The upload screen says once, quietly: `1080p previews are ready fastest.`
## Task S3: the containers
**Files:** `deploy/docker-compose.yml`, `.env.example` style files, `deploy/vps/*`, `deploy/postgres/*`, `docs/operations/deploy.md`, `launch-checklist.md`, deploy tests.
- [ ] Memory: postgres 1280m, api 512m, web 512m, worker-video 1536m, worker-general 1536m, render 1g, notifier 192m, watchdog 128m, caddy 256m. Both workers concurrency 1, 1 tool thread, at most 1 CPU each; render at most 1 CPU.
- [ ] CPU priority: `cpu_shares` so that with both CPUs busy with media the site still gets its time (postgres, api, caddy 1024; web 1024; notifier 512; workers and render 64), and a low I/O priority for the workers as an optional extra (`deploy/docker-compose.ioweight.yml`, off by default, used only after the host preflight in deploy.md).
- [ ] Never build images on the server: confirm that release uses images built elsewhere; say so in the docs.
- [ ] Disk: `SCRATCH_MAX_BYTES` 12 GiB per worker, `SCRATCH_MIN_FREE_BYTES` 10 GiB, log rotation, at most the current and previous images kept by the release script, alert at 80 % used. Write the 80 GB budget as a table in `deploy.md`.
- [ ] Postgres tuned for 1280m and SSD with few connections (`shared_buffers` 320MB, `effective_cache_size` 2GB, `work_mem` 8MB, `maintenance_work_mem` 96MB, `max_wal_size` 2GB; keep what is already safer); connection pools of api, workers, notifier sum below `max_connections` with room for backup.
- [ ] Node: a heap limit that fits 512m. 4 GB swap stays for the host; containers keep no swap.
- [ ] A test or script check that the ceilings add up to at most 7.2 GB, so nobody raises them unnoticed.
## Task S4: proof (coordinator, when Docker runs)
- [ ] The production stack under these limits, held to 2 CPUs and 8 GB: 20 people browsing and commenting while a 4K ProRes film, an EXR and a GLB are processed. Pages and API p95 under 500 ms, no container killed, no job lost, disk inside the budget. Numbers go into `docs/operations/deploy.md`.
