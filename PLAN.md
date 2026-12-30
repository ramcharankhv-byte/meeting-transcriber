# Local Meeting Transcriber: Plan

Status: **Stages 1 to 3 done, plus an early installer (from stage 6) for the
first public release. Waiting for approval to start stage 4.**
Facts checked 2026-12-30.
"Unmeasured" means we have no number from our own machine yet.

## Product (version 1)

A Windows background app that captures the microphone and all computer audio, shows a live
transcript, and saves it with timestamps. Offline after the first model download.

Decided:
- Rust from the start. No Python prototype, so no rewrite stage.
- Windows only.
- All speech is treated as English. There is no language check.
- Users wear earphones. **Show this as a note in the app:** with speakers, the mic also hears the
  other people and their words appear twice.
- Only open-source licensed code and models.
- It must feel like a normal background app: nobody should need to close it to save the CPU.

Window (Tauri, MIT/Apache-2.0):
- Two switches: **Record sound** (everything the computer plays: meetings, videos, songs) and
  **Record mic**. Either can be changed while recording. One Start/Stop button, disabled when both
  switches are off. The app remembers the last choice; on first launch, sound is on and mic is off.
- **Start fresh (↻):** clears the page, resets the clock and begins a new file. Works while recording
  without losing audio. Saved files are never deleted.
- Colours: black, lime (computer sound) and pink (mic, recording, problems). No others.
- Live transcript and a visible recording indicator.
- A switch that is off costs nothing: that source is not captured and has no stream.
- Tauri draws its window with WebView2 (Microsoft's browser engine), which adds RAM. Closing the
  window while recording frees it, and transcription continues from the tray. Closing it when not
  recording quits the app.

Known limits: sung lyrics will be less accurate than speech, non-English audio produces wrong text,
and copy-protected audio may not be capturable.

Not in version 1: speaker names, summaries, translation, echo cancellation, macOS, automatic
meeting detection.

## Targets

The CPU numbers are proposals to confirm in stage 1.

| Target | Limit | Status |
|---|---|---|
| RAM while transcribing, whole app | under 1 GB (raised from 600 MB on 2026-12-30: accuracy matters more) | Medium engine peaked at 628 MB in 4 minutes; window and long runs unmeasured |
| CPU, transcription off | about 0%, model unloaded | Unmeasured |
| CPU, on but nobody speaking | under 2% of the whole CPU | Passes: 0.4% in a 20 s silent run |
| CPU, during speech | under 15% of the whole CPU on average | Not yet with Medium: 17.5% with one source, 25% with two. Work on this in stage 4 |
| Final text after a phrase ends | under 3 s for 95% of lines | Passes. With two sources: Small 1.83 s, Medium 2.96 s |
| Lost audio in 60 minutes | none | Unmeasured |

Test machine: Ryzen 5 4500U, 6 cores, 15.4 GB RAM. The 8 GB target needs a separate test.

## Model choice

WER = word error rate, lower is better. AMI is a dataset of real meetings.

| Model | License | Size | AMI WER | Decision |
|---|---|---|---|---|
| Moonshine Streaming Medium | MIT | 269 MB, 8-bit | 10.68% | **Default** |
| Moonshine Streaming Small | MIT | 142 MB, 8-bit | 12.54% | Optional "light" mode |
| Parakeet TDT 0.6B v3 | CC-BY-4.0 | 2.51 GB, full size | 11.39%, or 16.73% streaming | No: larger, weak when streaming |
| Nemotron Streaming 0.6B | NVIDIA's own license | 0.67 GB, 4-bit | 17.05% at that size | No: license rule, and weaker on meetings |
| Whisper Large v3 Turbo | not checked | not checked | 16.13% | No: weaker on meetings, not built for streaming |

Caution: Moonshine's figures come from its makers and use the full-precision model. The compressed
model running live may do worse, as Nemotron's did (11.80% to 17.05%). Stage 1 measures this.

## Processing architecture

```
mic (WASAPI)       -> capture thread -> ring buffer -> gate \
                                                              engine thread -> events -> window
system (loopback)  -> capture thread -> ring buffer -> gate /   one model             -> file
                                                                two streams
```

One process, four threads: two capture, one engine, one for the window and saving.

### 1. Capture: never lose audio
- Copies audio into the ring buffer and does nothing else: no model calls, no files.
- Computer sound uses Windows "process loopback", set to **every app except our own**. It does not
  depend on which output device an app uses. The mic follows the Windows default device.
- Windows converts both to 16 kHz mono, so we write no conversion code.
- Every packet has a clock time. Gaps are filled with silence, so sample number = time.
- If a device fails, capture reports it and retries every second.

### 2. Ring buffer: absorb delays
- Fixed size, 10 s per source (640 KB each).
- If it fills, the loss is counted and shown, and later audio keeps its correct time.

### 3. Gate: do no work in silence
- A cheap volume check. During silence the model does not run at all.
- Set to let audio through when unsure. Moonshine's own voice detection does the precise work.
- Keeps the last 0.5 s, so the first word is not cut off.
- Stays open about 1 s after speech, so the model can finish the line.

### 4. Engine: one thread owns the model
- Moonshine runs calls on one model one at a time, so more engine threads would only wait.
- Each source has its own stream, so words never mix and each line is labelled "Me" or "Others".
- Whichever source has waited longest goes next.
- **Adaptive updates:** live text refreshes about once per second. When passes take longer, wait
  longer between them, up to the delay limit. Under load, live text gets less frequent; no audio
  or accuracy is lost.
- Runs at below-normal priority, so the meeting app always wins.

### 5. Sessions: keep memory flat
- Moonshine never removes lines from a stream, and has a `return_audio_data` option for the audio
  attached to each line. An hour of 16 kHz audio is about 230 MB per source.
- So: turn that option off, and start a fresh stream after a pause or every few minutes. The
  Start fresh button already swaps streams without losing audio, so stage 4 can reuse that code.
- Each session stores its clock start. Line time = session start + time within the session.

### 6. Output
- Unfinished lines go only to the window. Finished lines are added to the file immediately, so a
  crash loses at most the current line.
- Audio stays in memory and is never written to disk.
- The window app saves to `Meeting Transcriber` in the home folder, not Documents, which OneDrive
  often uploads. The terminal app saves to `transcripts` in the current folder.

### Accuracy without more CPU
- **Key terms:** Moonshine can favour a list of names and jargon. Let users add their own.
- Separate streams, the 0.5 s of kept audio, and letting unsure audio through.

## Code layout

One Rust crate. Split it only when there is a reason.

| File | Job |
|---|---|
| `src/capture.rs` | Sound and mic into ring buffers, in step with the clock |
| `src/engine.rs` | Runs the model over the sources that are on; takes commands, sends events |
| `src/moonshine.rs` | The only model `unsafe` code: a small wrapper for the C functions we use |
| `src/stats.rs` | CPU and RAM used by our program |
| `src/transcript.rs` | Saves finished lines to a text file |
| `src/main.rs` | Terminal app |
| `app/src/main.rs` | Window and tray icon. Owns the recording, so the window can be closed |
| `app/ui/` | The page: plain HTML, CSS and JavaScript, no Node.js or framework |
| `src/bin/bench.rs` | Benchmark for WAV files, with its own simple loop |

The benchmark shares the model wrapper but not the engine. When the gate is added in stage 4, it must
be used by both, or benchmarks will not test the real path.

Crates: `tauri` and its single-instance plugin (MIT/Apache-2.0), `wasapi` (MIT), `rtrb` ring buffer (MIT/Apache-2.0). There is no Moonshine crate,
so we call its C API directly.

## Biggest risks

1. **CPU with both sides talking.** Unmeasured. If Medium is too heavy, use Small.
2. **Thread count.** By default Moonshine uses one thread per fast core. Our controls: an
   undocumented single-thread switch (`MOONSHINE_ORT_SINGLE_THREAD`), a Windows core limit, and
   how often the model runs. Recheck the switch when upgrading Moonshine.
3. **Live accuracy** may be below the published numbers.
4. **C API safety.** Returned text is only valid until the next call, so copy it immediately.
5. **Session restarts** could cut a word. Only restart after a finished line.
6. **Bundled parts.** Licenses checked on 2026-12-30: all open source, listed in
   `THIRD-PARTY-NOTICES.txt`. Run `tools/notices.py` again after changing a dependency.
7. **Consent and privacy.** It hears everything played, and recording laws vary by place.

## Stages

| Stage | Result | Done when |
|---|---|---|
| 1 | Processing core: WAV file to timestamped text | Speed, RAM and WER measured for Small and Medium, model chosen |
| 2 | Live sound and mic capture | Each can be turned on or off; labels and timestamps correct after silence |
| 3 | Tauri window with the two switches | Start, stop and live text work; RAM measured with window open and closed |
| 4 | Gate, adaptive updates, sessions | CPU targets met, RAM flat |
| 5 | 60-minute real meeting test | All targets checked, go or no-go |
| 6 | Tray icon, settings, installer | A new user can install it and record |

### Stage 1 results (2026-12-30, Ryzen 5 4500U, other apps open)

Real-time runs. CPU is a share of the whole CPU; delay is from the end of a phrase to final text.

| Run | CPU | Peak RAM | Delay, middle / 95% |
|---|---|---|---|
| Small, one source, 20 s | 10.2% | 299 MB | 0.58 / 1.02 s |
| Small, two sources, 38 s | 20.1% | 351 MB | 1.10 / 1.83 s |
| Medium, one source, 30 s | 17.5% | 491 MB | 1.06 / 1.56 s |
| Medium, one source, limited to 2 cores | 14.2% | 492 MB | 1.88 / 3.51 s |
| Medium, one source, one thread | 12.0% | 490 MB | 2.24 / 2.89 s |
| Medium, two sources, 38 s | 24.9% | 557 MB | 1.43 / 2.96 s |

Accuracy on AMI meeting ES2004a, one mixed recording of four people in a room:

| Section | Small | Medium |
|---|---|---|
| 1:30-3:30, nobody overlapping, 223 words | 9.4% | 6.7% |
| 5:00-9:00, 38% of words overlapping, 507 words | 32.3% | 27.8% |
| Peak RAM in the 5:00-9:00 run | 381 MB | **628 MB** |

- Overlapping speech in one stream is the main accuracy problem: mostly missing words, not wrong
  ones. Separate mic and sound streams help with "me over others", not with two remote people.
- `vad_threshold=0.3` did not help (Small stayed at 32.3%).
- `vad_max_segment_duration=8` cut Medium to 549 MB but raised WER from 27.8% to 31.4%.
- Small samples from one meeting: good for comparing settings, not a final accuracy claim.
- Still unmeasured: runs longer than 4 minutes, an 8 GB laptop, a comparison with Google.

### Stage 2 results (2026-12-30, Medium, live sound)

- Timestamps: a clip played at 6.0 s and again at 23.0 s was labelled 00:06 and 00:23.
- Capture is clean: captured sound matched the source file 95-99.8% with a constant offset, measured
  after another app's sound had stopped.
- CPU 17.2%, peak RAM 572 MB with both sources on, 50 s run, speech on one side only.
- No lost audio in any run.
- Sounds playing together are mixed: a video under a meeting makes both harder to transcribe.
- Not tested: unplugging devices, a real meeting app, runs over 50 s.

### Stage 3 results (2026-12-30, Medium)

RAM is memory only we use, measured in short runs. Longer runs use more (see stage 1).

| State | App | Window | Total |
|---|---|---|---|
| Just opened | 4 MB | 77 MB | 81 MB |
| Recording, window open | 429 MB | 95 MB | 524 MB |
| Recording, window closed | 429 MB | 0 MB | 429 MB |
| Stopped again | 28 MB | 87 MB | 115 MB |

- Capture starts when Start is pressed, before the model has loaded, so first words are kept.
- Speech into the mic is transcribed and labelled "Mic". Its accuracy is not measured.
- Not tested: tray menu clicks, quitting from the tray while recording.

### Stage 1 steps
1. Install Rust and Microsoft's C++ Build Tools. Neither is on this laptop.
2. Download the Moonshine Windows library and the Small and Medium models.
3. Concepts: samples, sample rate, calling C from Rust, `unsafe`, ownership.
4. Write `moonshine.rs`: load, create stream, add audio, transcribe, free.
5. Feed a WAV file at real speed and print timestamped lines.
6. Feed two WAV files at once, to imitate both sides of a meeting.
7. Measure peak RAM, CPU, delay and WER, and record the results here.

Test audio: AMI meeting ES2004a (AMI Meeting Corpus, CC BY 4.0) with its reference transcript.

Exercise: change the update interval from 1 s to 0.25 s and to 3 s. Predict the effect on CPU, delay
and accuracy, then measure.

## Sources

- https://github.com/moonshine-ai/moonshine (`core/moonshine-c-api.h` for threads, streams, options)
- https://huggingface.co/UsefulSensors/moonshine-streaming-medium (Moonshine WER)
- https://arxiv.org/html/2602.12241 (Moonshine latency)
- https://arxiv.org/html/2604.14493v2 (Parakeet, Nemotron and Whisper WER)
- https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording
- https://github.com/bastibe/soundcard/issues/166 (silence differs by sound card)
- https://github.com/Zackriya-Solutions/meetily (MIT, ideas only)
