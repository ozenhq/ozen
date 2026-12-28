# ozen

Local meeting copilot for macOS (אוזן, "ear"). While you're in a Zoom / Meet / Teams call, ozen
listens and transcribes the call, knows who is speaking, and lets an assistant (Claude Code in a
terminal) see your screen and answer questions about the meeting as it happens.
Everything runs on your Mac by default: no bot joins the meeting and no audio leaves the machine. Only a speech
server you set (see the speech model below) receives audio.

## What it does

- **Hears the call and the room.** The recorder (`src/bin/rec/main.rs`, run as `target/recorder/ozen` so macOS
  lists it as ozen) uses ScreenCaptureKit to record three streams in chunks that end when
  you pause, 15s at most, so a line shows about a second after it is said:
  - `call`: audio from meeting apps only (Zoom, Chrome, Teams, Slack, FaceTime, Discord)
  - `mic`: your microphone
  - `local`: every other app, e.g. a video or the `say` command. Never transcribed; it only
    tells the transcriber when the computer itself is talking.
- **Transcribes Hebrew and English.** On macOS, by default: on-device Whisper (large-v3-turbo, run on the GPU in Rust by `src/whisper.rs`) per utterance, language picked between `he` and `en`
  for each one: Hebrew goes to [ivrit.ai's Hebrew-trained turbo](https://huggingface.co/mlx-community/ivrit-ai-whisper-large-v3-turbo-mlx),
  English to stock large-v3-turbo. Each call is hinted with the vocabulary (terms and names to spell right, e.g. Kev,
  PR, code review; `vocab.json`, edited through the MCP tools; an older `vocab.txt` moves there on the first edit) and the previous line. Known filler that Whisper invents
  on noise ("Thank you.", "תודה רבה") is dropped, and so are lines where it loops one phrase ("Amen. Amen.
  Amen."). Older lines these filters would drop are hidden from the panel (ids in `junk.json`; delete it to show
  them again).
- **Drops echo.** A mic utterance that mostly overlaps call or local audio, in the voice that was playing then,
  is speaker bleed, not a person in the room, so it's discarded. That covers the computer reading text aloud and
  remote voices leaking into the mic. Someone in the room talking over the call keeps their line: their voice
  doesn't match what was playing.
- **Knows who's speaking.** Each utterance gets an ECAPA voiceprint (speechbrain's model, run in Rust by `src/ecapa.rs`) and is matched against voices
  already heard, so a person keeps one label for the whole meeting. Known people come from the
  [voices registry](https://github.com/tupe12334/voices-embedding-registry) and show by name.
- **Hears people talking at once.** In the room, on the call, or both: when voiceprints across an utterance
  disagree (two people at once, or one cutting in without a pause), `src/overlap.rs` separates it into one track per
  voice ([MossFormer2](https://github.com/modelscope/ClearerVoice-Studio), run in Rust on the GPU by `src/separate.rs`), splits each track where its
  voice changes, and each voice becomes its own line with its own speaker and time, so overlapping lines overlap in
  the timeline too. Only such utterances are separated, so a single speaker costs nothing extra. Separation is
  skipped while more than `OZEN_SEPARATE_BACKLOG` chunks (default 6) wait, so the transcript never falls behind.
  `ozen eval-overlap` scores it on real speech.
- **Learns from your tags.** Click any speaker name in the menu bar panel to set who really said that line.
  Each tag runs `ozen tag`, which retrains (`src/train.rs`): every person's voiceprint becomes the average of all lines tagged as them
  (stored in the registry, so tags accumulate across meetings), untagged lines are relabeled with the new
  prints, and the live transcriber reloads them.
- **Lets you hear a line before tagging it.** Not sure who said a line? **▶ Play** at the top of its menu plays it, and
  the menu comes back so you can pick a name while it plays. The transcriber keeps the audio of every line it isn't sure
  about (an unnamed or unknown speaker, or one it doubts) as a small clip in `clips/` (`src/clips.rs`, ~14 MB per hour
  of speech, local only, last 7 days); other lines play while their chunk is still in `recent/`.
- **Shares voices across your Macs** (without [sync](#sync); with it, each Mac rebuilds the same voiceprints
  from the synced tags and nothing goes to the registry). The registry is a git repo that every Mac clones into `~/ozen/voices`.
  `ozen start` pulls it, the running transcriber pulls again every few minutes (`PULL_EVERY` in `src/transcribe.rs`),
  and every retrain starts from the newest registry and pushes when it's done. Tags made on two Macs at the same
  time both survive: a push that loses the race rebuilds on top of the other Mac's and pushes again. Offline, the
  retrain commits locally and the next one pushes it. Because each retrain resets `~/ozen/voices` to the remote
  before rebuilding, change voices by tagging, never by editing files there. A Mac's own tags live in its
  `tags.json` and `lines.jsonl`, which never leave it; that's what the rebuild re-applies.
- **Keeps your data ready to sync.** Lines, tags, fixes, places and the vocabulary are saved as CRDTs: every
  record has a version, deletes leave a tombstone, and new ids name the Mac that made them, so two Macs' folders
  merge without conflicts, whatever the order. Files from older versions load as they are. `ozen merge DIR`
  merges another ozen folder (another Mac's, a backup) into this one. What's synced and how: [src/crdt.rs](src/crdt.rs).
- **Syncs between your Macs, with nothing kept on a server.** See [Sync](#sync).
- **Ignores voices you don't want.** A video playing next to the Mac isn't part of the meeting: click its speaker
  name and pick **Ignore this voice**, or **Ignore all N lines by S3** to mark every nearby line of that speaker at once.
  Each ignore is its own voice (Ignored, Ignored 2…); pick **Same voice as Ignored 2** when it's that video again.
  Those lines, and earlier ones that sound like them, turn grey and leave the timeline, and the transcriber stops
  writing that voice from then on. Ignored prints stay on this Mac (`ignore.json`), never in the registry. To undo,
  tag the line as a person or **Clear tag**, or use a voice's **Stop ignoring** in **Voices…**.
- **Shows how far behind transcription is.** **Timebar…** in the panel (or the right-click menu) draws every
  recorded chunk per stream on a local-time bar with a line at now: done, still waiting, or skipped on an error.
  Scroll or drag back through history, pinch or ⌘-scroll to zoom, **Now** to follow live. Under it, how long after
  recording each chunk was done and how many were waiting at each moment; above it, the backlog, median delay,
  speed against real time, chunks done per minute and when the backlog clears at that pace. The transcriber logs each
  chunk it finishes to `pace.jsonl` (local only, last 14 days); chunks from before that log show as done at an unknown time.
- **Manages voices in one place.** **Voices…** in the panel (or the right-click menu) lists everyone ozen has heard:
  people with their line counts and last few lines, this run's unnamed speakers (S1, S2…), and the ignored voices.
  Rename a person (an existing name merges the two), name or ignore an unnamed speaker in one go, ignore or forget a
  person, or stop ignoring. Forget and merge ask first; forgetting clears the tags on this Mac only. Click a line to
  see it in the transcript.
- **Improves itself: the loop.** Every retrain also
  1. calibrates the same-voice threshold from your tags (the cutoff that best separates same-person from
     different-person similarities), which the live transcriber picks up immediately;
  2. scores every untagged line and queues the ones it's least sure about (near the threshold, or nearly tied
     between two people; the transcriber scores new lines the same way as they arrive, so they don't wait
     for a tag). They show an orange **?**, and **Review N** jumps to the most uncertain one and asks
     who said it. Review only asks about the last 10 minutes: past that, nobody remembers who said what;
  3. logs leave-one-out accuracy to the registry's `history.jsonl`; the footer shows it with the starting value.

  Answering Review is the fastest way to improve it: in a simulation with four similar voices, 12 tags picked by
  Review got untagged-line accuracy to 100% with 2 lines still unsure, versus 98% with 35 unsure for 12 random tags.

- **Learns from your text fixes.** Click a line's text in the panel to correct what was said (empty restores it).
  `ozen fix` keeps the fix in `fixes.json` and relearns `learned.json`, which the live transcriber reads:
  words your fixes add go into Whisper's hint (up to 30, most used first), and a correction you make twice
  (e.g. "פי אר" → "PR") is applied to new lines automatically (the line keeps Whisper's own text as `heard`, which later fixes learn
  from, so undoing a wrong correction cancels it). A correction is skipped while any fix keeps that phrase as right. Each fix also keeps its chunk audio in `fixes/`
  with the right text (`fixes/dataset.jsonl`), ready for fine-tuning a model later.

- **Runs from the menu bar.** Ozen.app (`ozen bar`) puts an ear icon in the top menu bar: click it for the live transcript
  (updates every 2s, Hebrew lines right-to-left) with **Start / Pause / Resume / Stop** buttons; right-click for
  the same controls. The icon is a red filled ear only while recording; otherwise it's monochrome (ear stopped, pause paused,
  hourglass finishing transcription) and the panel says what it's doing instead: **Not recording**, **Paused**,
  **Waiting for a meeting** (these two with the place you're at) or **Transcribing N chunks…**.
- **Transcription on or off (advanced).** The gear button in the panel (or **Advanced…** in the right-click
  menu) has a **Transcribe** switch, on by default, that applies right away. Off, recording goes on but nothing is
  transcribed (the audio waits in `chunks/`, taking disk space); back on, it transcribes what's waiting, then keeps up
  live, or stops once done if nothing is recording. Pause is hidden while off: without a transcriber loaded it would
  be the same as Stop. **Low priority** in the same window runs the transcriber at macOS background priority
  (`ozen priority low`), so it gives way to your other apps' CPU, disk and GPU work; the transcript can lag behind.
- **Choose the speech model.** **Model** in Advanced settings (or `ozen model whisper|fast|mine`) switches the live
  transcriber in a few seconds, mid-recording too, and only the chosen model stays in memory. Until you choose,
  macOS uses *Whisper*; Windows and Linux use *Fast*, because ozen runs on the CPU there and Whisper is too slow to
  keep up. *Whisper* writes punctuation. *Fast*
  ([EmbeddingGemma 2 ASR](https://huggingface.co/MaorB/embeddinggemma-2-asr-hebrew-english-streaming),
  run in Rust by `src/fast.rs`) hears Hebrew and English in one pass, but writes no punctuation or
  capital letters and does not use your vocabulary as a hint. *My voice* is Fast with a text part tuned on your
  own recordings: put that file, or a link to it, at `models/fast/mine.safetensors`. If a model doesn't load,
  the panel says why and the current one keeps working.
  **Speech server** runs the transcription on another server: `ozen model <url> [name]` (`https://` or `http://`) with
  any server that has an OpenAI-compatible `/audio/transcriptions` API (whisper.cpp, faster-whisper, vLLM, a hosted
  API); `name` is its model. **Each clip's audio goes to that server.** Use one you trust. `ozen model server` switches
  back to the saved one, and `ozen model whisper` (or any local model) switches away. An API key goes in `OZEN_STT_KEY`;
  ozen never writes it to a file, and it is sent only over `https://` or to `localhost`. An app started from Finder
  does not see your shell's variables: run `launchctl setenv OZEN_STT_KEY <key>`, then restart ozen. While the server
  is down, answers with an error or answers without text, ozen keeps the chunks and retries every 10 seconds;
  `ozen health` says so. `ozen process` waits until the server or the choice changes. `ozen stop` still ends after its
  drain limit, and the chunks wait in `chunks/`.
- **Timeline view.** Switch the panel to **Timeline** for the latest meeting (10 minutes of silence ends one, as in
  **Meetings**): when it ran and how long, then one lane per speaker with their talk time, share of the talk and a
  bar comparing it to whoever talked most. Unnamed voices that spoke under a minute, and lines nobody is sure of,
  share one **Other voices** lane. Every line is a bar showing its words when there's room. The meeting starts fitted
  to the panel; **− / +** zoom. Silences over 2 minutes shrink to a short break marker. Hover a bar for what was
  said; click it to jump to that line in the transcript.
- **Records always, or only meetings.** The **Always / Meetings** toggle in the panel (and right-click menu):
  - *Always*: records until you pause or stop, including the room mic and any audio from meeting apps.
  - *Meetings*: starts by itself when a meeting app (Zoom, Chrome/Meet, Teams, Slack, FaceTime, Discord) is using
    the microphone, and stops 20s after it releases it. Detected through Core Audio's per-process state, so it
    works for any call in those apps. Pausing or stopping by hand holds until the next meeting starts or ends.
    Relaunching the app never stops a recording in progress, and right after launch it waits for your location
    before a place decides anything.
- **Switches by place.** **Places…** (in the panel and the right-click menu) lists labeled places, each set to
  *Auto record*, *Record meetings only* or *Auto off*. While you're inside a place's radius, its setting replaces
  Always / Meetings; arriving or leaving applies right away, and a manual pause or start holds until then. Locate a
  place by typing its latitude and longitude, with **Use current location**, with **Pick on map** and a click, or
  by dragging its pin. Home and Work are there from the start with no location, so they do nothing until you set
  them. Places are saved to `places.json` in the ozen folder as plain JSON (fields and default radius: `Place` in
  `src/places.rs`). Where you are and which place that is are decided in Rust: `ozen place` (polled by the panel)
  keeps a `locate` watcher (`src/bin/locate.rs`, CoreLocation) running while some place has coordinates, and
  **Use current location** runs `ozen places here N`. The watcher carries Ozen's bundle id and signing certificate,
  so it uses the app's location permission; the app itself only shows the permission prompt. If the watcher
  can't get a location while the app can, the app supplies it until the watcher recovers, and `ozen health` warns only
  when neither can. The map is Apple's (MapKit): drag a pin to move a place, or **Pick on map** and click.

- **Hands meetings to an agent.** Switch the panel to **Meetings** for every past meeting (a silence of 10+ minutes
  starts a new one). Select one or more (⌘/⇧-click) and press **Open** to put their transcripts in a fresh folder
  under `context/`, then start Claude Code or Hermes there in a new Terminal window; the folder's `AGENTS.md` (and
  `CLAUDE.md`) tells the agent what it holds, and its `claude.command` / `hermes.command` reopen it with a double-click. **Auto add with Kev** also adds every other meeting that local [Kev](https://github.com/jaredpalmer/kev)
  (`localhost:8009`, override with `OZEN_KEV`) judges part of the same project or topic; its scores show before you pick the agent.
- **Ask about the meeting happening now.** **Ask AI** in the panel starts Claude Code or Hermes on the current
  meeting (one whose last line is under 10 minutes old), in `context/live/`. A background `ozen live-sync` rewrites
  that folder with the latest lines every 15s and exits when the meeting ends; the agent is told to reread it, and that
  `ozen look` shows your screen.
- **Lets any agent read and edit what ozen keeps.** `ozen mcp` is an MCP server: meetings, transcript lines (read,
  add notes, fix text, set speakers, delete), people, places, vocabulary and recording control. Tools are in
  [src/mcp.rs](src/mcp.rs). Add it to Claude Code with `claude mcp add -s user ozen -- ~/ozen/target/release/ozen mcp`,
  or to any MCP client as the command `~/ozen/target/release/ozen` with the argument `mcp`.

Output is `transcript.txt`:

```
[15:06:52] Ofek Gabay (room): אימבדין שלי, אני לא מוצא את זה
[15:09:41] S2 (call): Let's move to the launch timeline.
```

## Setup

Requires macOS 15+ on Apple Silicon, Xcode command line tools, [Rust](https://rustup.rs) (`cargo`) and `ffmpeg`.
Linux and Windows build the CLI and run its tests (`cargo nextest run`). Windows also records (`start`, `resume`,
`record`, `pause`, `stop`, `mic`), with `rec.exe` built by `cargo build --release`. It captures your microphone, the
meeting app's own audio (where Windows allows it) and the rest of the computer's audio. These are macOS only: the menu
bar app (`bar`, `dmg`, `open`) and its record mode, `look`, location, `priority low`, `play`, spoken eval cases,
sync keys (Keychain) and pairing. The low-disk warning is off on Windows. On Windows and Linux, `app` serves the
[panel](#windows-and-linux-panel) instead.

```sh
git clone https://github.com/ozenhq/ozen ~/ozen
git clone https://github.com/tupe12334/voices-embedding-registry ~/ozen/voices
cd ~/ozen && cargo run --release -- app   # builds the ozen CLI and ~/Applications/Ozen.app
```

Or, without Rust: download the DMG (built by [release.yml](.github/workflows/release.yml) for each `v*` tag on
main), open it and drag **Ozen** onto **Applications**. It isn't notarized, so the first open is blocked: go to System
Settings > Privacy & Security and press **Open Anyway**. On launch it unpacks its prebuilt CLI into `~/ozen`
(a git checkout there is left alone). It still needs `ffmpeg`. The same release as a tarball, for scripts:
`curl -L <tarball link> | tar xz -C ~` unpacks `~/ozen`.

Working on ozen? Run `git config core.hooksPath .githooks` once in the clone: a push that touches sync then
runs the sync tests first ([.githooks/pre-push](.githooks/pre-push)), since CI only runs once a day.
To try sync by hand, [scripts/sync-dev.sh](scripts/sync-dev.sh) runs a local relay (from the ozenhq/sync checkout
next to this one, or `OZEN_SYNC_REPO`) and two sandboxes syncing through it on a throwaway key; `--demo` checks a
tag made in one reaches the other.

Then open **Ozen** from Spotlight, Launchpad or Finder like any app. It lives in the menu bar (no Dock icon);
press Start there. After pulling new code, run `cargo run --release -- app` again to rebuild both.
On another Mac, run the same three commands; voices tagged on either one reach the other within a few minutes.

On the first Start, macOS asks **Ozen** for **Screen & System Audio Recording** and **Microphone** access;
grant both (System Settings > Privacy & Security), then press Start again. **Location Services** is asked for
only when you first locate a place; without it, places never match and recording follows Always / Meetings. The build signs the app and recorder
with a local self-signed certificate (created once in `~/Library/Keychains/ozen-signing.keychain-db`), so the
permissions survive rebuilds. The Whisper and ECAPA models download on first use. The MossFormer2 separator (~640MB) downloads in the
background on the first start; until it's ready, people talking at once stay merged in one line.

## Install on Windows

In PowerShell:

```powershell
irm https://ozenhq.com/install.ps1 | iex
```

It installs ffmpeg with winget if it is missing, unpacks ozen to `$HOME\ozen`, and adds a Start menu entry.
Don't run it if `$HOME\ozen` is your git checkout: it overwrites the files there.

To upgrade, first quit `ozen app` (**Quit** in the tray icon, or Ctrl+C in its terminal), run
`& "$HOME\ozen\target\release\ozen.exe" stop`, and wait until the same command with `status` says `stopped`: the last
words can take up to 2 minutes. Also close an AI assistant that uses ozen. Then run the install command again. It
keeps your `vocab.txt`.

Or by hand:

1. Install ffmpeg: `winget install Gyan.FFmpeg`, then open a new terminal.
2. Download [`ozen-latest-windows-x64.zip`](https://pub-c924dc0ced674b94a6c670ac43ee914b.r2.dev/ozen-latest-windows-x64.zip)
   ([release.yml](.github/workflows/release.yml) builds it for each `v*` tag on main). In PowerShell, unpack it into
   your home folder, so you have `$HOME\ozen`:
   `Expand-Archive -Force "$HOME\Downloads\ozen-latest-windows-x64.zip" -DestinationPath $HOME`.
   To upgrade, stop ozen as above. If you edited `vocab.txt`, copy it to another folder, because unpacking replaces it.
   Then unpack the new zip.

Then, for both ways:

1. In PowerShell, run `cd $HOME\ozen\target\release`. The binaries are not signed: if Windows blocks one, press
   **More info > Run anyway**.
2. Choose the speech model, if you want a model other than Fast. Without this step ozen downloads Fast (about 2 GB) at
   the first start and runs it here. On Windows every local model runs on the processor, and Whisper is too slow there
   for live speech. Fast writes no punctuation or capital letters. `.\ozen.exe model http://localhost:8000/v1` uses
   your own transcription server (add the model's name after the URL if it needs one).
3. `.\ozen.exe start` records and transcribes into `transcript.txt`; `.\ozen.exe stop` ends it. `.\ozen.exe app`
   opens the panel. To change the model there, pick one under **Model** and press **Use this model**. For a server,
   open **Speech server**, type its URL and press **Use this server**.

This build has not been tried on real Windows audio hardware.

## Windows and Linux panel

On Windows and Linux, `ozen app` serves a panel on `127.0.0.1` and prints its address, with the token after `#`.
Open that address in a browser. On Windows it also opens the browser and adds a tray icon (Start, Pause, Stop,
Open panel, Quit; Quit stops recording). The panel shows the status, warnings, the transcript and the speech model,
and it can set a speech server. Click a line's speaker to say who said it: the dialog plays the line, and tags a
person, a new name, an ignored voice, or clears the tag. Click a line's text to fix it; empty text removes the fix. An orange ? marks a line ozen is unsure about; Review N counts those still waiting (ten minutes each) and opens the most uncertain one. One `ozen app` runs per folder. Each run makes a new token; requests without it, or from another host or origin,
are refused.

The **Record** control under the buttons sets the record mode, saved in the folder. **Always** (the default) starts
recording when `ozen app` starts and at once when you pick it, and records until you pause or stop. **Meetings** starts
by itself while a meeting app (Zoom, Teams, Slack, Discord, Chrome or Edge) uses the microphone, and stops 20 s after it
releases it.
Meetings works on Windows only. The panel shows the meeting app in use. A failed automatic start or stop, and the
Meetings warning on a system without Windows recording, show under Warnings. On Linux, Always fails at launch for the
same reason, because recording does not run there. The Windows record mode is not yet tested on a real Windows machine.

Only Windows records; on Linux, Start and Resume show a message. On a Windows older than 10 version 2004, ozen records
the call from the default output device, so set the call's speaker to that device. The audio of a call in an app ozen
doesn't know (not in the Meetings list above) isn't written down, only your microphone is. On that older Windows it is,
while an app from the list is open. Not on Windows or Linux yet: the timeline and meetings. Linux has no
installer or app menu entry either. The tray and the browser opening are only compiled on Windows (in CI),
not yet run on a real Windows machine.

## Sync

Your Macs exchange lines, tags, fixes, places and vocabulary with each other ([src/crdt.rs](src/crdt.rs) lists what
syncs) so each ends up with the same transcripts and speakers.

- **Mac to Mac, encrypted, nothing stored.** Macs on the same network talk directly; Macs elsewhere meet through a
  relay ([ozenhq/sync](https://github.com/ozenhq/sync)). Every frame is sealed with a key only your Macs hold
  before it leaves ([src/sync/seal.rs](src/sync/seal.rs)), and the relay only forwards frames between Macs connected
  at the same time and keeps nothing ([how the relay works](https://github.com/ozenhq/sync/blob/main/docs/architecture.md)).
  No meeting data, and no way to read it, is on any server.
- **Online together.** Because nothing is stored, two Macs catch up only while both are running: a laptop and a
  desktop that are never on at the same time don't sync until they are.
- **No relay at all**, if you'd rather: `ozen sync init --lan-only` syncs only between Macs on the same network.
- **Undo a bad batch.** Before a big batch from another Mac is merged, ozen saves a restore point;
  `ozen sync undo` goes back to it and pauses sync until `ozen sync init`.

Set it up on the first Mac with `target/release/ozen sync preview` (what would be shared), then
`target/release/ozen sync init --server wss://<your relay>` (or `--lan-only`). While Ozen.app runs it keeps
`ozen sync run` going in the background; `ozen health` says if it stops. To add another Mac, run
`target/release/ozen sync pair` on the first one (it puts a pairing code on the clipboard, hidden from clipboard
managers and cleared after two minutes), then `target/release/ozen sync join` on the new Mac and paste it at the
prompt if your Macs share a clipboard (Handoff's Universal Clipboard), or type it in: dashes, spaces and case
don't matter, and a typo is caught. The key goes Mac to Mac by your hand, never through the relay; a
LAN-only Mac's code makes the new one LAN-only too.

## Transcribe on another computer

When this Mac can't keep up (`ozen health` says the transcriber is catching up), let a stronger computer on the same
network run Whisper for it:

1. On that computer (Linux, macOS or Windows, with [uv](https://docs.astral.sh/uv/)), in a copy of this repo, start the
   worker with a key you make, for example `openssl rand -hex 32`:
   - macOS: `OZEN_WORKER_KEY=<key> uv run worker/ozen_worker.py --device cpu` (no CUDA on a Mac)
   - Linux: `OZEN_WORKER_KEY=<key> uv run worker/ozen_worker.py --device cuda` (with an NVIDIA GPU; `cpu` without one)
   - Windows (PowerShell, NVIDIA GPU): `$env:OZEN_WORKER_KEY="<key>"; uv run worker/ozen_worker.py --device cuda`

   Use `--device cpu` without an NVIDIA GPU; a CPU is usually slower than this Mac. The first run downloads the model
   (~1.6 GB). Open port 8790 in its firewall for the local network only.
2. On this Mac, write `worker.json` in Ozen's data folder (the folder that holds `chunks/`; from a checkout, the repo
   folder): `{"url": "http://<worker address>:8790", "key": "<the same key>"}`.

The transcriber reads `worker.json` for every clip, so no restart is needed; delete it to stop. `ozen health` shows the worker: off, set with no clip sent yet, up, down since a time with the last error, or declined Hebrew clips. Clips the worker
declines (not Hebrew) are transcribed here, and after a failure the Mac transcribes here for a minute before it tries
the worker again.

**The link is LAN-only.** The audio and the key go over plain HTTP. Ozen refuses a `worker.json` URL that is not a
private or link-local address, loopback, or a `.local` / `localhost` name, and the worker serves only private
addresses. The key is the only guard on the link, and anyone on that network can read the audio, the prompt names and the key. Use it only on a network you trust. TLS is not supported yet.

## Use

| Command | What it does |
|---|---|
| `target/release/ozen start` / `pause` / `resume` / `stop` | Same as the menu bar buttons. Pause keeps the transcriber loaded; stop finishes transcribing queued audio first |
| `target/release/ozen record` | Record without transcribing: chunks wait in `chunks/` until `process`. `stop` ends it |
| `target/release/ozen process` / `process stop` | Transcribe the waiting chunks without recording, then exit (while recording, keeps transcribing until the recording stops) / stop transcribing |
| `target/release/ozen status` | `recording`, `paused`, `stopping`, `processing` or `stopped` |
| `target/release/ozen health` | One line per problem the menu bar warns about: recording blocked, silent mic, transcriber down or behind |
| `target/release/ozen fix <line-id> "right text"` | Correct a line's text (what the panel does); empty clears. Relearns hint words and corrections |
| `target/release/ozen meetings` | Past meetings, newest first: id, start, minutes, lines, first words |
| `target/release/ozen gather [--kev] ID...` | Write those meetings into `context/<now>/`, print the files then the folder; `--kev` adds the ones Kev judges related |
| `target/release/ozen live [--open claude\|hermes]` | Write the meeting happening now into `context/live/` and print the folder; a background `live-sync` keeps it current every 15s until the meeting ends. `--open` starts that agent there |
| `target/release/ozen open DIR claude\|hermes\|finder` | Start that agent (or Finder) in a folder written by `gather` or `live` |
| `target/release/ozen ignore <line-id>...` | Tag lines as a voice to ignore (what **Ignore all** in the panel does). Retrains |
| `target/release/ozen mcp` | MCP server on stdio for agents (see [What it does](#what-it-does)) |
| `target/release/ozen app` | macOS: build and install `~/Applications/Ozen.app`. Windows and Linux: serve the [panel](#windows-and-linux-panel) |
| `target/release/ozen bar` | Build if needed and open Ozen.app |
| `target/release/ozen look [N]` | Screenshot to `screen-small.png` and print the last N transcript lines (tagged speakers, fixed text). Use it to answer "what's on screen / what was just said" |
| `target/release/ozen play <line-id>` / `play stop` | Play a line's audio in the background (stopping the one playing), to hear who said it before tagging |
| `target/release/ozen tag <line-id> "Dana Levi"` | Tag a line (what the panel does); empty name clears. Retrains and pushes the registry |
| `target/release/ozen timebar` | JSON of every chunk (start, stream, done / waiting / error / old, delay stats) that **Timebar…** draws |
| `target/release/ozen voices` | JSON list of people, this run's unnamed speakers and ignored voices (what **Voices…** shows) |
| `target/release/ozen name "Dana Levi" <line-id>...` | Tag those lines as a person, e.g. an unnamed speaker's lines. Retrains |
| `target/release/ozen rename <from> <to>` / `forget <name>` | Move a person's tags to another name (merging into an existing one) / clear them on this Mac. `forget "Ignored 2"` stops ignoring that voice. Retrains |
| `target/release/ozen sync preview` | What turning sync on would share (counts, dates, places) and what it never sends; connects nowhere |
| `target/release/ozen sync init [--server URL \| --lan-only \| --relay]` | Make this Mac's vault key (Keychain) and turn sync on; `--server` saves the relay, `--lan-only` never uses one, `--relay` goes back to the saved one. See [Sync](#sync) |
| `target/release/ozen sync pair` / `sync join [--force]` | Copy a pairing code for another Mac to the clipboard (cleared after two minutes) / on the new Mac, paste it at the hidden prompt to join the vault; `--force` replaces a different vault key already there |
| `target/release/ozen sync undo` | Put the synced files back as they were before the last big batch from another Mac, and pause sync until `sync init` |
| `target/release/ozen retrain` | Rebuild voiceprints, relabels, ignored voices and accuracy from all tags |
| `target/release/ozen eval [--vocab 0,10,30] [--repeat 0,1,2] [--real] [--fresh]` | Score learning settings (hint-word cap, repeats before an automatic correction) on fixed spoken lines, best first. See [Tuning how fixes teach](#tuning-how-fixes-teach) |
| `target/release/ozen compare [N]` | Transcribe the last N real chunks (kept in `recent/`, 60 max, local only; the computer's own audio goes to `recent/local/` for replaying a missed echo) with stock vs Hebrew vs Hebrew+vocab, to judge changes on your own speech. Shows what the live filters keep, or `(dropped: …)` with Whisper's raw text. `OZEN_KEEP_AUDIO=0` keeps none |
| `target/release/ozen eval-overlap [ami] [he] [call] [--n 20]` | Score people-talking-at-once separation (`src/overlap.rs`) on real speech: AMI meetings, Hebrew speakers, call-codec audio. Recall and extra words with utterances whole vs separated, for overlaps and solos; downloads each set once to `eval/data/` |
| `cargo nextest run` | Every test: Rust unit tests (each file's in `<file>_tests.rs` beside it, loaded with `#[cfg(test)] #[path = "<file>_tests.rs"] mod tests;`), `tests/cli.rs` running the CLI on sample folders (`OZEN_DIR`) the way the panel calls it, and `insta` snapshots (`cargo insta review` after an intended change) |
| `target/release/ozen show [N]` | Last N lines with tag-corrected speakers and fixed text |

## Tuning how fixes teach

`ozen eval` learns from half of a fixed set of lines (as if you had fixed them) and scores each setting on the
other half: word error rate, English terms spelled right, word error rate on plain Hebrew, and words invented on
quiet noise. The lines are in `eval/cases.jsonl`, spoken by macOS's Hebrew voice (Carmit); `--real` uses your own
fixes instead (`fixes/dataset.jsonl`). It's deterministic: Whisper runs with the live transcriber's decode and
filters, seeded per clip, and results are cached by audio, prompt and that code, so a rerun prints the same table and
a sweep only transcribes new prompts. Once a setting wins, set it as `LEARN` in `src/fixes.rs`.

The synthetic lines are few and in one voice. Treat a small gap between settings as noise, and confirm a winner
with `--real` once you have a few dozen fixes.

## Limits

- Lines arrive ~15–30s after speech (chunked, not streaming).
- English terms spoken inside Hebrew are the weakest spot; add them to the vocabulary. Distant voices in the room are hard to hear.
- You talking over the computer voice or a remote speaker can be dropped as echo when your voices sound alike.
- macOS Speak Selection isn't heard on `local` (ScreenCaptureKit doesn't capture that system voice), so text it reads
  aloud is transcribed as a room speaker. Marking that voice with **Ignore this voice** can drop it.
- Up to two voices at once are separated; a third merges into one of them. Overlaps in utterances under ~2s
  aren't detected, and utterances under 1s inherit the previous speaker.
- Live speaker matching is online (no re-clustering); tagging a few lines fixes past and future labels.

## Privacy

In *Always* mode the mic records everything said near the Mac, not only meetings; use *Meetings* mode to limit it.
This records and transcribes other people. Tell participants, and follow your local recording laws.
[If ozen recorded you](docs/privacy.md) explains it for them, in plain words; link it in your meeting invites.
Voiceprints are biometric data: keep the registry private and enroll only people who agreed.
With [sync](#sync), everything that leaves a Mac is encrypted for your other Macs only, and the relay keeps nothing.
With a speech server set (`ozen model <url>`), the audio of each clip goes to that server; the default keeps it on the Mac.
`places.json` holds where you live and work. It stays on the Mac and is gitignored; don't copy it into shared
folders. Your location is never sent anywhere, but viewing the Places map fetches tiles for that area from
OpenStreetMap's servers.
