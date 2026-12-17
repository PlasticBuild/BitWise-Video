# BitWise Video 0.3 • Windows x64

[Download a release](https://github.com/PlasticBuild/BitWise-Video/releases/latest) and extract the Windows ZIP. Review the FFmpeg requirements below and run Install.ps1. The per-user install is under %LOCALAPPDATA%\Programs\BitWise Video. Videos are processed locally. No account is needed. GitHub is contacted for update checks unless disabled. Release signatures are checked inside the app. Windows Authenticode signing is separate and not included. The executable uses existing media tools on this computer.

## Interface

- **Convert → Live** shows a sampled source image, frame number, encoder throughput, media time, speed, estimated encoding time remaining, bytes written and progress. Analysis and verification are separate stages. A completed encode still has to pass verification before replacement.
- **Job queue** displays actual video thumbnails loaded on demand. Select Grid for three columns or List for compact rows. Scroll using the mouse wheel, trackpad or scrollbar. Home, End, Page Up and Page Down also work. Select the running job for live details.
- **Overview** shows cumulative source and output sizes. It includes successful exports, even when copies are kept. Hover over the chart to compare the same number of videos.
- **About** opens the latest release, source and Windows Startup Apps. Enable login launch with Install.ps1 -EnableStartup or add a shortcut with the --tray argument to shell:startup. Use Windows Settings → Apps → Startup to disable it.

## Updates

Automatic checks are enabled by default. Turn them off in About or use Check for updates. The app contacts the GitHub Releases API at most once per day after a successful check. A failed check may retry in 30 minutes. Only stable vMAJOR.MINOR.PATCH releases newer than the running app qualify. GitHub receives normal network request metadata, never local filenames, usage counts, settings or media.

The updater authenticates the version and executable with the embedded RSA-3072 public key before staging or launching an update. It waits for the active conversion to end, persists the queue and restarts. The previous executable is retained as BitWiseVideo.previous. Automatic updates replace the executable only. The installer ZIP includes the updated guide and icon. Rebuilds and forks need their own release location and signing key to publish automatic updates.

## First conversion

1. In **Convert → Settings**, click the preset tile to cycle through profiles. Choose Gameplay or Competitive FPS for Call of Duty. Leave Smart and Copy audio selected. Start with Keep original.
2. **Analyze only** compares software AV1 and H.265 on samples. Click the History entry for per-codec scores. No permanent video is created. **Studio → Dry run** queues a folder analysis. **Storage report** aggregates the latest passing estimates per file version across the library.
3. Choose **Add videos** or **Add folder**. Jobs begin automatically when the system is available. Click rows in Job queue to cancel waiting jobs. Pause suspends the active encoder. Skip stops the job.
4. See History for the result. Exports use .bitwise.AV1.mp4, .bitwise.H265.mp4, .bitwise.NVENC.mp4 or .bitwise.Audio.mp4. An existing export is never overwritten.
5. Use **Compare** for a synchronized three-second midpoint loop sampled at 12 fps. Choose the original, then its export. Drag across the picture, pause, step or use 2× zoom. This scaled preview is intended for quick comparison. Check full-size playback before replacing unique recordings.

Numbers are editable with Enter to apply and Escape to cancel. Other tiles cycle. Jobs and watch rules retain a snapshot of their settings. The process activity report can be exported as JSON in History. It includes local paths.

## Encoding and analysis

Preset rates are based on 1080p30. Presets scale for pixel count and frame rate and cap the initial video target at about 66% of known source video bitrate. Custom accepts a fixed target in kbps. Encoder speed affects both output quality and processing time. Advanced offers a constant-quality override (lower means higher quality), file-size ceiling in decimal MB, keyframe interval and limits for video height and frame rate. Setting a target rate disables constant-quality override. Actual rates vary. Audio-only keeps the video bitstream.

Smart compares short AV1 and software HEVC trial encodes. Profiles other than Custom can retry at 40% higher bitrate. NVENC is a separate GPU option. Smart favors smaller estimated outputs that meet the quality threshold, gives credit for higher scores and optionally favors faster encoding. If a full output misses quality or savings, Smart can try the other codec. Always judge the completed file. Sample estimates can differ from full exports.

VMAF is sampled, typically over three one-second windows, not all frames. Adaptive mode for gameplay uses a keyframe change heuristic on clips up to five minutes. It also adjusts the initial rate from prior successful jobs in the same category and preset. Balanced with adaptive mode recognizes game and camera names in paths, including Call-of-Duty and SteelSeries Moments. Recognition is heuristic. Use an explicit preset for predictable handling. Gaming profiles measure structural similarity in upper and lower image bands. This is a proxy for HUD detail, not OCR or direct reticle recognition. The middle test window includes whole-frame SSIM and PSNR. Changed resolution or frame rate uses an adapted reference, so these scores cannot measure detail lost by downscaling.

Copy audio is recommended for multiple game, voice and microphone tracks. AAC is useful for compatibility. Opus is optional for smaller speech and music tracks where supported. Avoid repeatedly compressing lossy audio. Audio-only exports reject files that fail the minimum savings rule. Multichannel sources require Copy. MP4 may not support every source stream.

BitWise checks complete decode, frame count, dimensions, duration, audio track count and stream hashes for copied audio. It preserves the original modified time and attempts to carry metadata and chapters. Proprietary data, subtitles, HDR metadata and attachments may not transfer. Use Keep original for important footage. Tagged 10-bit BT.2020 HDR is opt-in, with output tag checks and original retention. SDR VMAF is not an HDR perceptual metric. Retain the master for grading and dynamic metadata.

## Automation and recovery

- **Watch folders** indexes existing files without converting them. It checks approximately every 15 seconds while available. New or modified files must stay stable for at least 60 seconds and pass an exclusive-open check. Watch completed exports, not a live recording directory. Avoid overlapping rules. Removing a rule does not cancel waiting jobs.
- **Protection** monitors named applications, CPU, GPU, fullscreen activity, battery and optional idle time. Specify executable names separated by commas. Polling takes approximately three seconds. Fullscreen ChatGPT is exempt from the fullscreen heuristic. CPU and GPU limits still apply. NVIDIA temperature readings use nvidia-smi when available. No CPU temperature sensor is required. Paused processes retain memory.
- Minimize to tray and click its icon to restore. Closing exits. Automatic startup is optional. On restart, interrupted non-replacement jobs with unchanged sources can requeue. Inspect interrupted replacements manually. After a crash check for partial .bitwise- files before retrying.
- **Keep original is the default.** Replacement is a separate opt-in confirmation per batch or watch registration. It verifies the new file, publishes a separate export and then moves the original to the Recycle Bin or holds it beside the source under a .bitwise-recovery-…bak name. The verified MP4 receives the base name. If the final rename fails, keep the verified export under its marked name. Use local fixed disks with Recycle Bin support. Back up valuable files independently.
- **Studio → Recovery** cycles through immediate recycling and 7, 14 or 30 days of retention. Use **Review / restore** to move a held file to a separate restored filename. On expiry the app checks both digests before requesting recycling while the app runs. Changed or missing files are left for manual review. History opens the Windows Recycle Bin. Windows controls final retention. BitWise does not empty the bin.
- **Exact duplicates** uses SHA-256. **Replay matches** compares one frame per second for up to 50 selected recordings, first 15 minutes per clip. Reported five-second or longer matches are suggestions. No automatic cutting or deletion of overlaps.
- **Benchmark** measures local output quality, size and speed on generated 720p60 footage. Optional hardware retesting checks CPU identifier and display adapter names at startup. Synthetic rankings can differ from gameplay.

## Storage and portability

Lifetime savings compare logical source and output bytes across successful app exports. Tests, earlier manual work and retained originals are excluded from the conversion count. Actual free space may differ. The lifetime chart plots cumulative GB before (red) and after (blue) each verified conversion. Hover for precise totals. Storage report includes estimated audio reduction, time, categories, folders and drive forecast assuming the past 30 days repeat. Energy is estimated from elapsed time, including pauses, and the user-selected power assumption. It is not a meter reading.

History, settings and reports are local under %LOCALAPPDATA%\BitWise Video. Close BitWise before backing up library.json. The previous state is library.bak. Do not share those files without checking recorded paths. If uninstalling, exit, remove any enabled startup shortcut in Protection, then remove only the program folder and app shortcuts. Keep the data folder and recovery files until you have reviewed them.

## Reinstall and build

Install.ps1 copies the program, icon and guide into the current user's Programs directory and creates Desktop and Start Menu shortcuts. Close the app before updating. No administrator privileges are required.

Fallback locations are ffmpeg.exe and ffprobe.exe under C:\Program Files\Lian-Li\L-Connect 3\x64 and FFmpeg with VMAF under C:\Program Files\File Converter. Updates to those programs may affect BitWise. For a portable setup supply trusted ffmpeg.exe, ffprobe.exe and a VMAF-enabled FFmpeg named vmaf.exe under tools beside the installed executable. Encoding needs libsvtav1, libx265, libopus, AAC and optionally hevc_nvenc. No third-party media binaries are redistributed.

Build with stable Rust on Windows x64 using cargo build --release --locked. Run cargo test --locked for unit tests including a disposable text-file recycling test. With the UI closed, BitWiseVideo.exe --check runs synthetic conversions and a benchmark, writing check.txt under the data folder. The test can defer for game or resource protection. It uses deliberately permissive quality thresholds to test code paths. These are not recommended library settings.



## Library and folder presets

Library displays completed video conversions from local history and opens the output at its saved path. No extra copies are created. Grid and List show the newest videos first. In-app playback uses the optional 64-bit VLC 3 desktop runtime installed in its default Windows directory. Choose a video to play, click the timeline to seek and use Back to library to stop.

Add folder prompts for a preset for that batch. Watch folder stores its own preset for incoming clips. Change it from the dropdown on that folder’s row. Existing jobs keep their assigned settings until you explicitly apply a batch preset. Selecting a folder preset leaves the folder’s codec, audio and original-file handling unchanged.
