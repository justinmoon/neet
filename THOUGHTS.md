**Context**
- Observed: local mic heard in addition to remote; glitchy audio; xruns on both capture and playback; noticeable delay.
- Code areas reviewed: `neet/src/audio/*`, `neet/src/codec/opus.rs`, `neet/src/rtc/*`, and CLI integration.

**Echo (hearing myself)**
- Not locally looped: normal call path sends local capture to remote and plays only remote tracks. No explicit local feedback in `handle_connection_with_audio_context`.
- Echo cancellation misconfigured:
  - Bug: `WebrtcAudioProcessor::init()` uses playback channels for both capture and playback. This mis-configures AEC.
    - In `neet/src/audio/processor.rs`:
      - `let capture_channels = self.0.playback_channels.load(..);` should load `capture_channels`.
  - Playback processing chunk size is wrong for AEC:
    - In capture, frames fed to the processor are 10ms at 48k stereo (correct, 480 samples/ch = 960 interleaved).
    - In playback, frames fed to `process_render_frame` are sized using the output device sample rate, not the 48k engine rate. AEC expects matched 10ms frames on both capture and render at the same rate (48k). This mismatch breaks AEC timing/correlation.
- Net effect: even if the remote is not intentionally mixing back your signal, weak/broken AEC on their side will let your voice leak back, and you’ll hear it. Fixing the above on both peers should materially reduce it.

**Glitches and XRUNs**
- Critical mixing bug (playback):
  - In `playback_loop`, `out_buf` is never zeroed each tick. It accumulates samples across iterations, causing distortion and unpredictable levels.
  - Fix: call `out_buf.fill(0.0);` at the start of each loop iteration before mixing sources.
- Playback underflows (`playback xrun: ... missing`):
  - `build_playback_stream` pops everything available from the ringbuffer each callback (`unprocessed.extend(state.consumer.pop_iter())`), then pushes only what fits into the device callback. That’s fine, but starvation still happens when producers are late:
    - `MediaTrackOpusDecoder::tick` returns `Ok(ControlFlow::Continue(0))` when it deems the buffer too small, and even injects extra “silence ticks” after a few underflows to “increase latency.” This can cascade into more underflows at the output callback.
    - Recommendation: replace the ad-hoc “remaining_silence_ticks” with a target-latency jitter buffer (e.g., keep N ms buffered; if below, output zeros but still push full-size frames so the output side stays clocked) and avoid growing latency heuristically.
- Capture overflows (`record xrun: failed to push out 960 of 960`):
  - Indicates the capture ringbuffer is full when the capture callback tries to push a 10ms frame. Likely causes:
    - The capture loop drains only a single 20ms slice per 20ms tick regardless of backlog. A burst of callbacks (or resampler timing) can outrun it, quickly filling a 320ms buffer during startup or load spikes.
    - The encoder sink does work on the capture thread’s consumer side. If tick processing runs long, the buffer fills.
  - Mitigations:
    - Increase capture ringbuffer depth (e.g., from 16×20ms to 64×20ms) to ride over bursts.
    - In `capture_loop`, drain more aggressively when backlog is high (e.g., while `consumer.occupied_len() >= one_tick`, pop multiple ticks in a single iteration) or run at 10ms cadence to match producer cadence.
    - Ensure sinks never block; the current Opus encoder is OK, but keep it lightweight.

**Delay**
- Sources of extra latency:
  - Initial playback latency injects 20ms of silence on startup.
  - `MediaTrackOpusDecoder` deliberately adds 4×20ms = 80ms of extra “silence ticks” when underflows happen more than twice.
  - Hardware/device buffers are configured near 20ms but may be larger depending on OS.
  - Resamplers contribute internal delay (already accounted for in delay reporting to AEC).
- Recommendations:
  - Remove/replace the “add silence ticks to grow latency” hack with a bounded jitter buffer and explicit target-latency (e.g., 60–120ms), trimming when above target and padding when below.
  - Keep both capture and playback processor frames at 10ms/48k to stabilize AEC and reduce rebuffering artifacts.

**RTP/Opus timestamping and pacing**
- Likely wrong timestamp increments on sender:
  - `OpusEncoder::push_sample` returns `sample_count = self.samples.len() as u32`, which is the interleaved sample count (stereo = 1920 samples for 20ms), but RTP timestamps should advance by samples-per-channel (960 for 20ms at 48k). Using 1920 doubles the timestamp step and can destabilize jitter buffering at the receiver.
  - Fix: divide by channel count when passing `sample_count` into `MediaFrame` for the RTP packetizer.
    - Store the channel count in `OpusEncoder` and output `per_channel_sample_count`.
- In `rtp_receiver`, `sample_count` metadata is computed as `sample_rate / duration`, which is inverted; the correct relation is `duration * sample_rate`. This field isn’t used by the decoder, but it’s misleading and should be corrected.

**Other observations / smaller nits**
- AEC delay wiring looks reasonable: capture/playback callbacks estimate their own callback->device delays and add resampler delay before setting `stream_delay_ms`. Once channel counts and frame sizing are fixed, this should help AEC.
- Using `spin_sleep` in loops is okay for coarse timing, but it’s CPU-hungry and imprecise under load. Consider event-driven designs or shorter ticks (10ms) to better match the producer cadence.

**Concrete Fixes (suggested patches)**
- AEC init bug:
  - In `neet/src/audio/processor.rs` `fn init(&self)`, change the `capture_channels` line to read from `capture_channels`, not `playback_channels`.
- Playback mixing bug:
  - In `neet/src/audio/playback.rs` `playback_loop`, add `out_buf.fill(0.0);` at the top of the loop before mixing sources.
- AEC frame sizing on playback:
  - In `build_playback_stream`, use `frame_size = ENGINE_FORMAT.sample_count(DURATION_10MS)` for `process_render_frame` chunks (still resample after processing).
- RTP timestamp step for Opus:
  - Track and use the channel count in `OpusEncoder` and set `sample_count = interleaved_len / channels` when emitting `MediaFrame` for the RTP packetizer.
- Receiver sample_count metadata:
  - In `rtp_receiver`, compute `sample_count = (duration.as_secs_f32() * sample_rate as f32) as u32`.
- Capture overruns and decoder underflows:
  - Increase ringbuffer depth and/or drain multiple ticks per `capture_loop` iteration when backlog is high.
  - Replace the ad-hoc “silence ticks” with a bounded jitter buffer with a target latency.

**Why these map to your symptoms**
- Hearing yourself: AEC misconfig (wrong channels) + mismatched render frame sizing prevents effective echo cancellation; your voice leaks from the remote’s speaker into their mic and is sent back.
- Glitches/xruns: playback mixer accumulation bug causes distortion; incorrect RTP timestamp step stresses the jitter buffer; capture loop not draining aggressively enough causes producer overflows; decoder’s silence injection causes periodic starvation on the output side.
- Delay: explicit silence-injection and conservative buffering add 80–100ms+ on top of device and encode/decode latencies.

If you want, I can implement the above surgical fixes now (channels init, playback frame sizing/zeroing, RTP sample_count, receiver metadata) and we can re-test. Longer-term jitter buffer tuning can follow after we stabilize the basics.

