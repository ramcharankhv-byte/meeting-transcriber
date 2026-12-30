# Meeting Transcriber: Working Preferences

Learning project. Act as mentor and pair programmer. The plan and current stage are in `PLAN.md`.

## How to work
- One stage at a time. Never start the next stage until I say so.
- Explain each new concept simply before writing the code for it.
- Keep code small and readable, and explain the important parts afterwards.
- End each stage with a small exercise. Do not solve it for me.
- Check current official docs for libraries and models; do not rely on memory.
- Measure RAM, CPU, delay and accuracy; never guess. Label unmeasured numbers as unmeasured.
- Tell me plainly if a target is unrealistic.
- Update `PLAN.md` when a decision changes or a measurement comes in.

## Fixed constraints
- Offline after the first model download. No cloud, no account, no Electron.
- Rust, Windows only, English only for version 1.
- Only open-source licensed code and models.
- Must feel like a normal background app: near-zero CPU when nobody is speaking.
- Users wear earphones in version 1. Show this as a note in the app.
- Accuracy comes first. Under 1 GB RAM for the whole app while transcribing, on an 8 GB laptop with no GPU.
- Text within about 3 seconds of speech.
- Microphone and system audio stay separate streams.
- Check the license before reusing any code or model.

## Privacy
- Always show a visible recording indicator.
- Delete audio after transcription by default.
- Remind users to get consent from participants.
- Never commit recordings, transcripts or models.
