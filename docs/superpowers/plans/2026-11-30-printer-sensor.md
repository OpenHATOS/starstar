# Printer enclosure sensor plan

Connect the Raspberry Pi camera to the Grove Vision AI V2 and use the
XIAO ESP32-S3 as the monitor's Wi-Fi host. Use a development computer to
record camera and acoustic signals before moving detection onto either board. The first
Starstar release should show a recent printer image and surface alerts for
review. See the [hardware research](../../research/2026-11-30-printer-sensor-hardware.md)
and [firmware scaffold](../../../firmware/xiao-esp32s3/README.md).

## 1. Bench bring-up

1. Record the camera sensor and ribbon, XIAO variant, Grove board
   revision and firmware versions. Confirm that a known supported camera
   produces a color image in SenseCraft. Save the exact firmware and model
   identifiers so results can be repeated.
2. Pull images over Grove USB serial on the development computer. Measure resolution,
   median and 95th-percentile JPEG size, frame rate, capture-to-recorder
   latency, and timeouts over a representative print. Repeat the test over
   header UART with the XIAO once the bridge exists. Track inference
   cadence with and without images enabled.
3. Capture a continuous mono WAV track on the same computer with a separate
   microphone. Start at 48 kHz PCM16 if supported. Test clipping, dropouts
   and timestamp drift with the enclosure closed. Use the same recordings
   to compare lower sample rates before selecting an embedded audio format.
   If the Grove preview misses short events, use an available phone or
   webcam to record higher-rate reference footage for labeling.
4. Compare the Grove microphone SDK recording and, if present, the Sense
   microphone against the bench recording at the intended mount. Compare
   both normal and unusual sounds. Choose the capture path after checking
   usable bandwidth, signal quality and concurrent camera support.

Bench exit criteria are a decodable timestamped JPEG sequence, a synchronized
audio track for one full print, and repeatable measured image and audio
transport limits. Continue collecting on the bench computer if the XIAO link misses brief
cues or the embedded audio path still needs work.

## 2. Collect matched evidence

Record consecutive normal jobs as well as supervised, low-risk examples.
Include motion-only and fan-only samples, heat-up, homing, first layer,
travel/retractions, infill, pauses and cooldown. Vary model geometry,
material, speed, fan settings and enclosure state across sessions. Capture
naturally occurring failures, and end supervised tests before filament
builds up around the hotend or a loose part repeatedly strikes the toolhead.

| Label | Visual evidence to review | Acoustic hypothesis |
| --- | --- | --- |
| Spaghetti | Growing loose strands beyond the expected part outline | Contact with loose strands might change sound late in the event |
| Detached or lifting part | Part moves relative to the bed, corner lifts, or the nozzle drags it | Scraping or knocks may follow the initial movement |
| Hotend buildup (blob of death) | Material accumulates around the nozzle or heater block across frames | Sound change may require intermittent contact and could arrive after visible buildup |
| Feed failure | Expected extrusions leave gaps, thin tracks or absent deposition | Clicking or grinding may flag extruder skipping. Runout may sound like routine travel. |
| Normal and ambiguous | Record normal look-alikes and uncertain or occluded periods | Fans, travel, retractions and external noise are likely confounders |

Store each session with a session ID, Starstar printer and job identifiers
where available, a frame index, WAV, printer status and progress, and a
manifest of firmware, camera, microphone, mount, lighting, print profile
and enclosure settings. Timestamp on capture with a monotonic clock and
store a UTC reference. Record frame sequence and audio sample offsets.
Use a visible and audible marker at the start and end of bench recordings
to estimate clock offset and drift. Mark missing data and approximate
timestamps explicitly.

For each observed event, record onset range, type, severity, review time,
confidence and evidence references. Mark induced examples and uncertain
cases in the manifest. Use synchronized observations, printer state and
post-print inspection for labels. Save the raw recordings locally for
analysis and define access, retention and deletion before collecting
enclosure audio that may contain speech. Start with three sessions per
failure mode when available for feasibility. Rare cases can remain open
until independently observed.

The ASD3DP authors provide synchronized operating sound, G-code, telemetry
and extruder/collision labels on an unenclosed Voron. Use it to exercise an
audio analysis pipeline and inform annotation. Collect local data to
measure transfer to the user's printer, enclosure and microphone.
[ASD3DP paper](https://dcase.community/documents/workshop2026/proceedings/DCASE2026Workshop_Kim_5.pdf) · [Dataset and manifests](https://github.com/LUDO-Lab-Research/ASD3DP)

## 3. Test the sound hypothesis

- Compare a simple audio baseline (log-mel features with a classifier or
  normal-sound anomaly score), a vision baseline (motion or region change,
  then a small classifier or detector if needed), and score-level fusion.
  Compare on the same held-out jobs with and without printer-phase context.
- Split by complete print session. When data allows, hold out full model
  geometries, print profiles and a recording day. Use validation jobs for
  thresholds and persistence, then freeze them before measuring test jobs.
- Report per-failure event recall, false alerts per active print-hour,
  detection delay from labeled onset, and the fraction of time each signal
  is available. Count alert episodes and inspect missed cases. Use
  matched false-alert rates to judge where audio detects earlier or
  detects more. Report the number of independent events behind each result.
- Keep audio if it improves recall or warning time at the same review
  burden. For a failure mode that benefits from vision and audio at
  different times, keep the two scores and store the evidence used for the
  alert. Move inference onto a board after the host experiment establishes
  the preprocessing, model size, latency and deployment constraints.

## 4. Bring images and alerts into Starstar

1. Start with a bounded latest-JPEG buffer on the XIAO. As an
   initial monitoring target, try one fresh image per second, with explicit
   capture age and stale/offline state. Measure the end-to-end rate before
   choosing between refreshing individual JPEGs and offering a continuous
   stream. Timestamp and number frames at capture and drop old queued
   frames if the network falls behind.
2. Add a device-scoped authenticated HTTPS ingest path bound to a specific
   printer and sensor. Validate JPEG content and cap request sizes and
   rates. Store only the latest image initially. Use a boot/session ID plus
   a sequence number to handle retries and discard late frames. Test
   timeout, reconnect, duplicate and stale cases. Keep device credentials
   out of client and firmware source and limit them to their own ingest.
3. Add a Starstar-managed camera source that reuses the existing camera
   authorization and display where practical. Today Starstar's camera
   routes forward snapshot operations to PrusaLink, and the web component
   displays that snapshot. Define an explicit source and freshness
   indicator before adding a higher-rate view.
   [Camera routes](../../../crates/api/src/routes/cameras.rs) ·
   [Snapshot component](../../../web/app/components/CameraSnapshot.vue)
4. Publish incident metadata with observation time, sensor health, job
   association and an evidence reference. Show grouped advisories to an
   operator for review. Keep device credentials limited to observations.
   Evaluate automatic printer actions as a separate product decision after
   measuring false alerts across many ordinary jobs and failure modes.

The initial integration milestone is a fresh image on the correct printer
page during an ordinary job, an explicit stale state after disconnect,
automatic recovery after reconnect, and a reviewable advisory linked to
its evidence. The data milestone is a per-failure comparison of audio,
vision and fusion on held-out jobs, with enough detail to choose sensors
and prioritize the next recording sessions.
