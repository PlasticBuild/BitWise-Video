# BitWise Video

**Compress videos, convert whole folders, and organize your exports on Windows.** BitWise Video compares AV1 and H.265 on samples of your footage, estimates the space you could save, and checks each finished MP4. All video processing runs locally.

[**Download BitWiseVideo.exe for Windows x64**](https://github.com/PlasticBuild/BitWise-Video/releases/latest/download/BitWiseVideo.exe) · [Setup](#setup) · [First conversion](#first-conversion) · [Encoder benchmark](#choosing-an-encoder-on-your-pc) · [Donate on Ko-fi](https://ko-fi.com/plasticbuild)

One download for Windows 10 and 11. The installer reuses compatible FFmpeg and VLC tools and downloads only what’s missing. Built in Rust by [PlasticBuild](https://github.com/PlasticBuild).

![BitWise Video tracking storage savings across a local video collection](docs/overview.png)

## What do you want to compress?

| Your collection | Starting preset | Check before converting the whole folder |
| --- | --- | --- |
| Phone videos and family recordings | Balanced | Faces, low-light scenes, orientation and sound |
| Camera, drone and GoPro footage | Camera or High quality | Foliage, water and movement. Keep masters for editing |
| Software demos, lectures and tutorials | Screen capture | Small text, diagrams and cursor movement |
| Livestreams and long recordings | Livestream | Speech clarity and audio sync after seeking |
| Gameplay from OBS, ShadowPlay or SteelSeries Moments | Gameplay or Competitive FPS | Fast camera turns, fine details and separate voice tracks |
| A mixed archive of older MP4 files | Storage saver | Try several representative files. Already compact videos may have little to gain |

## From one file to a whole library

**Try one video first.** Choose **Analyze only** to compare quality and estimated output size. Export a copy with **Keep original**, then check the result in Compare and play it on your usual device. Re-encoding is lossy, and editing metadata may not survive.

![Live conversion showing a preview, estimated size range, and time left for the clip and queue](docs/convert.png)

**Convert a backlog or watch for new files.** Use **Add folder** for existing videos. Give each watched folder its own preset for new arrivals. For example, keep fine text sharp in a tutorial folder and prioritize space in a folder of casual recordings. BitWise can pause for games, demanding apps, high CPU or GPU use, and battery power.

![Watched folders with independent presets for travel, tutorials, streams and game recordings](docs/folders.png)

**Track your savings.** The Overview graph compares the original files in red with the converted files in blue. For example, 100 minutes of video at an overall bitrate of 20 Mbps takes about 15 GB. At 8 Mbps, that same footage takes about 6 GB. The 9 GB difference becomes free space only after the original copies are removed.

**Find the clip again.** Library shows completed video exports with filenames, thumbnails and durations. Hover over a video in Library or Job queue for a muted three-second loop in its thumbnail. Move left or right across the thumbnail to scrub through the clip. Previews stop when you move away and respect processing pauses. Select a Library video to play, pause, mute or seek. The library points to the output files without making another copy. Moving a file breaks its saved link.

![Library grid with illustrated video thumbnails, names, lengths and file sizes](docs/library.png)

*The screenshots use illustrated demo footage and sample numbers. Actual savings depend on your source files and settings.*

<details>
<summary>Example workflow for SteelSeries Moments gameplay clips</summary>

A recording that looks great during a match can be expensive to keep forever. If your Moments clips are high-bitrate H.264 files, a second encode with AV1 or H.265 may use considerably less space. The MP4 extension alone doesn't tell you the codec or whether conversion is worthwhile. Already compact recordings may be best left alone.

1. **Pick a difficult clip.** Try a Call of Duty firefight with a fast camera turn, smoke, small HUD text and team chat.
2. **Test both codecs.** In **Convert → Settings**, choose Gameplay or Competitive FPS, Smart video, Copy audio and Keep original. Run **Analyze only** and check the sample scores in History.
3. **Export one clip.** Use **Add videos**. Check the reticle and text in Compare, then play the full export on your usual device. Check the game, microphone and chat tracks if you record them separately. Re-encoding is lossy, and editing metadata may not survive.
4. **Process your backlog.** Use **Add folder** for existing recordings. Keep originals until you've verified the results and backed up the footage you care about.
5. **Automate new highlights.** Add the folder in **Watch folders** and choose its preset. The rule skips existing files. Protection can pause work when a game is running, when CPU or GPU load rises, or while on battery.

</details>

## Clip Review

Open **Library → Clip Review** for ranked suggestions. **Picks** shows action candidates. **Quiet** flags mostly black, still, or apparently idle footage. Click **Info** for an in-app recap, original filename and event timeline. Select an event to start two seconds before the displayed time. Click the video to pause or resume. Double-click its left or right half to jump up to five seconds, stopping at intervening gold event markers. Mouse Back returns to the preceding view.

With AI ratings and descriptions enabled, estimated kills earn 10 points each, multi-kill streaks add 6 per extra kill and other awards add 2 each. An escalating streak counts once. AI highlights and motion break ties. BitWise identifies the game from the filename first. Folder names are a fallback for generic filenames. For supported Battlefield and Call of Duty filenames, BitWise samples the magazine and crosshair at 24 fps for up to three minutes. A small local digit classifier tracks ammo drops. Detected hit-marker flashes are paired with recent shots. Estimates (~) can miss short bursts or confuse weapon swaps, replays, nonstandard HUD layouts and overlapping hit markers. A repeated game-reported percentage or labeled hit and shot totals can supply a fallback. A dash means no reliable figure. Accuracy is excluded from ranking.

Overview aggregates reviewed library clips with analysis enabled, counting each output path once. Deaths require recognized English death or killcam text. Being downed alone does not count. Overall accuracy divides detected hits by measured shots, excluding game-reported percentages. These estimates are not account statistics. Overlapping recordings can show the same play twice.

**Overview → Montage** and **Library → Montage** offer Mixed, Headshots, Kills, Multi-kills and Awards. Select a game and preview the proposed scenes. Each window includes three seconds before and two seconds after the event, merging overlaps in each recording. Export creates a separate 1080p60 H.264 MP4 with stereo AAC from the first audio track or silence. Choose a new filename outside watched folders. Your originals remain unchanged. **Actions** includes the folder, history, analysis and import shortcuts. With AI descriptions enabled, local Windows OCR checks central English kill notices and awards twice per second for up to three minutes. Kill estimates group overlapping medals and notices. They can miss quick alerts or include replay footage. No scoreboard or lifetime statistics are inferred. Click the thumbnail to play. No renaming, deleting or uploading.

Use **Convert → Settings → Clip Review** or **Protection → Clip Review** for the global review and AI switches. The **Review** menu on a watched folder or inside a library folder overrides the default features for that folder and its descendants. The nearest override wins. Turn AI off globally to keep only motion analysis. Disabling a feature hides its results and stops new work for that feature. Existing suggestions remain in the local clip-review.json cache.

Review runs behind conversions and respects pauses and game protection. It checks up to the first three minutes of completed library videos at three samples per second. The score measures motion and bursts, not gameplay skill. Optional local AI sees four images near the motion peak, without audio. It can mistake camera movement for action and miss quiet highlights. A temporary contact sheet is removed after analysis. Low-memory systems and RAM targets under 2560 MB skip AI.

**Settings → AI review** lets you edit or reset the local prompt. To switch models, choose Model, then a trusted llama.cpp-compatible vision GGUF and its matching mmproj GGUF. Keep both files in place. Choose the built-in Qwen3-VL option to switch back. Results already saved are preserved. The model sees four stills and may misread a HUD or miss a play. Quiet is a suggestion. Clips you choose to remove can be restored from Library → 7-day bin before expiry.

**Trim & Montage** in the sidebar opens both editing tools. Hover over the player timeline for a frame and timestamp. Gold markers show detected events. In Clip Review, choose Info → Awards to replay a possible medal. Other HUD includes notifications such as UAV and Equipment destroyed. These earn no award points. Headshots and multi-kills are separate categories.

Lifetime size savings include the largest verified trim reduction per source from this build onward. The comparison measures smaller output files. The original still occupies disk space. The chart shows conversion history only.

**Trim** in the player starts with the entire video selected. Seek and click In and Out, or use Suggest on a reviewed clip. Preview stops at Out. Save trimmed copy queues an H.264/AAC MP4 outside watched folders. Done closes the controls. The original stays in place.

**Auto trim** is off by default. Enable it in Settings → AI review with motion scanning enabled. Newly analyzed clips under three minutes can produce a separate .bitwise-trim.mp4 next to the source. Review looks for sustained motion and detected events, leaves 2.5 seconds before and 3 seconds after, and only cuts edges of at least five seconds. No middle sections are removed. Commentary and subtle activity can be missed. Copies use additional storage and are excluded from watched-folder conversion.

Home filters gameplay estimates and rotating highlights by game, or combines all games. Job queue shows the current review stage and upcoming reviews alongside conversions.

Setup installs [llama.cpp CPU and Vulkan tools](https://github.com/ggml-org/llama.cpp/releases/tag/b13839) and [Qwen3-VL-2B-Instruct Q4_K_M with its Q8 projector](https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct-GGUF/tree/52d6c8ffea26cc873ac5ad116f8631268d7eb503). Enable local AI in Settings. BitWise uses a compatible Vulkan device with at least 3 GB free and falls back to CPU. HUD detection uses Windows OCR and CPU processing. Review stays on your PC.

## Setup

1. [Download BitWiseVideo.exe](https://github.com/PlasticBuild/BitWise-Video/releases/latest/download/BitWiseVideo.exe) on Windows 10 or 11 x64. Run it and confirm installation for your account. No administrator access is required. The executable does not carry a Windows Authenticode signature.
2. Setup checks saved locations, common installation folders, Windows app registrations and PATH for compatible tools. If needed, it downloads [FFmpeg with VMAF](https://github.com/GyanD/codexffmpeg/releases/tag/9.1) and [VLC 3 x64](https://download.videolan.org/pub/videolan/vlc/3.0.23/win64/) over HTTPS, checks SHA-256 and extracts private copies alongside BitWise. Allow about 1.8 GB of downloads on a clean PC, including local AI. Setup checks file hashes and reuses matching files. Windows may ask for approval to install the Microsoft Visual C++ runtime if missing. Setup uses Windows curl and tar. Your system player and file associations stay unchanged.
3. Launch from Setup, the Desktop or the Start menu. Start with **Keep original**. No account is required. Disable automatic GitHub checks in About if desired. App updates replace the executable only. Run the latest installer to refresh the private tools.
4. The `.sig` file is for the built-in updater. You only need **BitWiseVideo.exe**.

**Resize the workspace.** The sidebar stays open at 1,060 logical pixels or wider. In a narrow window, the icons stay clickable. Hover over the sidebar for 250 ms or click the F9 button below the logo to open the full menu until the pointer leaves. F9 also works on the keyboard. Click the logo to open About. The queue and Library show more columns and rows when space allows.

**Standardize a folder.** Open Library, choose the folder and select Recompress. Select AV1 or H.265 to queue only videos encoded with the other codec. The library groups CPU and GPU exports by their video format. Originals stay in place. The app skips existing destinations and applies its quality and minimum savings checks. Some clips may have no smaller acceptable export.

**Changing a preset during conversion restarts the active encode** if it hasn't begun committing the output. The footer preset also updates queued videos and new manual jobs. Folder rules have independent presets for incoming files.


## Interface

**Compact navigation** appears below 940 logical pixels of window width. At or above that threshold the full sidebar stays visible. Hover over the icons for 250 ms, click the F9 button or press F9. If your pointer slips outside, you have 100 ms to move back before the menu starts closing. Page changes use a short fade and upward motion. BitWise respects the Windows animation preference.

| Compact queue | Expanded menu |
| --- | --- |
| ![Narrow queue with the icon rail and F9 button](docs/queue.png) | ![Temporary navigation over the same queue](docs/menu.png) |

<details>
<summary>See the folder browser and About screen</summary>

![Library folders with counts, storage and codec breakdowns](docs/collection.png)

![About with version, update controls and PlasticBuild support link](docs/about.png)

</details>


- **Convert → Live** shows a sampled source image, frame number, encoder throughput, media time, speed, estimated clip and queue times, bytes written and progress. Analysis and verification are separate stages. A completed encode still has to pass verification before replacement.
- **Job queue** displays actual video thumbnails loaded on demand. Select Grid for responsive columns or List for compact rows. Scroll using the mouse wheel, trackpad or scrollbar. Home, End, Page Up and Page Down also work. Select the running job for live details. In the full sidebar, select **Local processing** to open the running conversion or the queue when idle. Select **by PlasticBuild** to visit the author’s GitHub profile.
- **Overview** shows cumulative source and output sizes. It includes successful exports, even when copies are kept. Hover over the chart to compare the same number of videos.
- **About** opens the latest release, source and Windows Startup Apps. To enable login launch, add a shortcut with the --tray argument to shell:startup. Use Windows Settings → Apps → Startup to disable it.

### Choosing an encoder on your PC

Open **Studio → Hardware → Benchmark** when the queue is idle. BitWise encodes generated 720p60 footage with Balanced and Fast CPU presets and tests NVIDIA NVENC, Intel Quick Sync (QSV) and AMD AMF using the color depth chosen in Convert settings. It checks the decoded frame count, codec, bit depth and quality before offering successful hardware modes under **Convert → Settings → Video codec**. Run the benchmark again after changing the driver or color depth. The availability of an encoder in FFmpeg alone does not establish hardware support. QSV and AMF use bitrate mode.

![Convert settings showing the video codec, speed, color depth, and RAM settings shortcut](docs/options.png)

CPU AV1 uses SVT-AV1 with runtime instruction selection. Try Fast to shorten encoding time, then check the quality and size on a representative clip. The fastest test encoder can produce larger output or miss your quality target. The benchmark leaves the current queue and encoder selection unchanged.

### Memory and time estimates

Open **Convert → Settings → RAM settings** or **Protection**. Automatic adapts to available hardware and reduces parallelism on systems with 8 GiB of RAM or less. Memory efficient uses a 1,024 MB target. Choose Custom, type a target from 256 to 262,144 MB and press Enter. Escape cancels the edit.

![Memory options and load protection](docs/protection.png)

These are soft targets. BitWise samples the working sets of the app and its direct media workers. It trims the thumbnail cache, suspends preview loading under memory pressure and limits parallelism for new CPU encodes. Already running encodes can exceed the target. Windows and other applications use additional memory.

The live size counter shows bytes already written. The separate final size range uses the chosen video sample, audio and outcomes from up to 40 comparable conversions. The range stays fixed during encoding. If output exceeds the range, BitWise flags it and displays the actual size during verification.

**Convert → Live** and the tray tooltip show estimated time left for the current clip and the queue, including the current clip once. Estimates use live throughput and recent successful jobs, including verification. Unknown clip lengths use typical job times. The app shows Learning until it has a basis for an estimate. Pauses, retries and a mix of video lengths can change the result.

## Updates

Automatic checks are enabled by default. Choose **Update** to download and verify the release, or **Dismiss** to skip that version. **Never show again** disables future automatic prompts when you select either button. In About, select **Update prompts: Off** to enable prompts again, clear the dismissal and check immediately. Manual checks remain available. Turn them off in About or use Check for updates. The app contacts the GitHub Releases API at most once per day after a successful check. A failed check may retry in 30 minutes. Only stable vMAJOR.MINOR.PATCH releases newer than the running app qualify. GitHub receives normal network request metadata, never local filenames, usage counts, settings or media.

The updater authenticates the version and executable with the embedded RSA-3072 public key before staging or launching an update. It waits for the active conversion to end, persists the queue and restarts. The previous executable is retained as BitWiseVideo.previous. Approved updates replace the executable only. The same executable contains the installer, guide and icon. Rebuilds and forks need their own release location and signing key to publish automatic updates.

## First conversion

1. Open **Convert → Settings** and pick a preset for your footage. Start with **Balanced**, **Smart** video, **Copy** audio and **Keep original** if you are unsure.
2. **Analyze only** compares software AV1 and H.265 on samples. Click the History entry for per-codec scores. No permanent video is created. **Studio → Dry run** queues a folder analysis. **Storage report** aggregates the latest passing estimates per file version across the library.
3. Choose **Add videos** or **Add folder**. Jobs begin automatically when the system is available. Click rows in Job queue to cancel waiting jobs. Pause suspends the active encoder. Skip stops the job.
4. See History for the result. Exports use .bitwise.AV1.mp4, .bitwise.H265.mp4, a hardware-specific MP4 suffix or .bitwise.Audio.mp4. An existing export is never overwritten.
5. Use **Compare** for a synchronized three-second midpoint loop sampled at 12 fps. Choose the original, then its export. Drag across the picture, pause, step or use 2× zoom. This scaled preview is intended for quick comparison. Check full-size playback before replacing unique recordings.

Numbers are editable with Enter to apply and Escape to cancel. Other tiles cycle. Jobs and watch rules retain a snapshot of their settings. The process activity report can be exported as JSON in History. It includes local paths.

## Encoding and analysis

Preset rates are based on 1080p30. Presets scale for pixel count and frame rate and cap the initial video target at about 66% of known source video bitrate. Custom accepts a fixed target in kbps. Encoder speed affects both output quality and processing time. Advanced offers a constant-quality override (lower means higher quality), file-size ceiling in decimal MB, keyframe interval and limits for video height and frame rate. Setting a target rate disables constant-quality override. Actual rates vary. Audio-only keeps the video bitstream.

Smart compares short AV1 and software HEVC trial encodes. Profiles other than Custom can retry at 40% higher bitrate. GPU encoders are separate choices. Smart favors smaller estimated outputs that meet the quality threshold, gives credit for higher scores and optionally favors faster encoding. If a full output misses quality or savings, Smart can try the other codec. Always judge the completed file. Sample estimates can differ from full exports.

VMAF is sampled, typically over three one-second windows, not all frames. Adaptive mode for gameplay uses a keyframe change heuristic on clips up to five minutes. It also adjusts the initial rate from prior successful jobs in the same category and preset. Balanced with adaptive mode recognizes game and camera names in paths, including Call-of-Duty and SteelSeries Moments. Recognition is heuristic. Use an explicit preset for predictable handling. Gaming profiles measure structural similarity in upper and lower image bands. This is a proxy for HUD detail, not OCR or direct reticle recognition. The middle test window includes whole-frame SSIM and PSNR. Changed resolution or frame rate uses an adapted reference, so these scores cannot measure detail lost by downscaling.

Copy audio is recommended for multiple game, voice and microphone tracks. AAC is useful for compatibility. Opus is optional for smaller speech and music tracks where supported. Avoid repeatedly compressing lossy audio. Audio-only exports reject files that fail the minimum savings rule. Multichannel sources require Copy. MP4 may not support every source stream.

BitWise checks complete decode, frame count, dimensions, duration, audio track count and stream hashes for copied audio. It preserves the original modified time and attempts to carry metadata and chapters. Proprietary data, subtitles, HDR metadata and attachments may not transfer. Use Keep original for important footage. Tagged 10-bit BT.2020 HDR is opt-in, with output tag checks and original retention. SDR VMAF is not an HDR perceptual metric. Retain the master for grading and dynamic metadata.

## Automation and recovery

- **Watch folders** indexes existing files without converting them. It checks approximately every 15 seconds while available. New or modified files must stay stable for at least 60 seconds and pass an exclusive-open check. Choose a folder where recordings are saved after capture. Avoid overlapping rules. Removing a rule does not cancel waiting jobs.
- **Protection** monitors named applications, CPU, GPU, fullscreen activity, battery and optional idle time. Specify executable names separated by commas. Polling takes approximately three seconds. Fullscreen ChatGPT is exempt from the fullscreen heuristic. CPU and GPU limits still apply. NVIDIA temperature readings use nvidia-smi when available. No CPU temperature sensor is required. Paused processes retain memory.
- Close with **X** or minimize to keep processing in the system tray. Click the tray icon to restore the window. Hover over the tray icon for the current clip, encoding progress, clip and queue time estimates, and number still waiting. Right-click to **Pause conversions**, **Resume conversions** or **Exit BitWise Video**. Resuming still respects automatic game and load protection. Automatic startup is optional. On restart, interrupted non-replacement jobs with unchanged sources can requeue. Inspect interrupted replacements manually. After a crash check for partial .bitwise- files before retrying.
- **Black-frame check before replacement.** BitWise compares every decoded export frame with the corresponding original after applying the requested resize and frame rate. A frame counts as black when at least 98% of its pixels have limited-range 8-bit luma below 32. If only the export crosses that threshold, even for one frame, BitWise skips replacement and records the first affected frame in the job details. An incomplete scan also keeps the original. Very dark scenes near the cutoff can trigger a conservative skip. This adds a source decode and cannot detect a flash caused solely by a player or display.
- **Keep original is the default.** Replacement is a separate opt-in confirmation per batch or watch registration. It verifies the new file, publishes a separate export and then moves the original to the Recycle Bin or holds it beside the source under a .bitwise-recovery-…bak name. The verified MP4 receives the base name. If the final rename fails, keep the verified export under its marked name. Use local fixed disks with Recycle Bin support. Back up valuable files independently.
- **Studio → Recovery** cycles through immediate recycling and 7, 14 or 30 days of retention. Use **Review / restore** to move a held file to a separate restored filename. On expiry the app checks both digests before requesting recycling while the app runs. Changed or missing files are left for manual review. History opens the Windows Recycle Bin. Windows controls final retention. BitWise does not empty the bin.
- **Exact duplicates** uses SHA-256. **Replay matches** compares one frame per second for up to 50 selected recordings, first 15 minutes per clip. Reported five-second or longer matches are suggestions. No automatic cutting or deletion of overlaps.
- **Benchmark** measures local output quality, size and speed on generated 720p60 footage. Optional hardware retesting checks CPU identifier and display adapter names at startup. Synthetic rankings can differ from gameplay.

## Storage and portability

Lifetime savings compare logical source and output bytes across successful app exports. Tests, earlier manual work and retained originals are excluded from the conversion count. Actual free space may differ. The lifetime chart plots cumulative GB before (red) and after (blue) each verified conversion. Hover for precise totals. Storage report includes estimated audio reduction, time, categories, folders and drive forecast assuming the past 30 days repeat. Energy is estimated from elapsed time, including pauses, and the user-selected power assumption. It is not a meter reading.

History, settings and reports are local under %LOCALAPPDATA%\BitWise Video. Exit BitWise from the tray before backing up library.json. The previous state is library.bak. Do not share those files without checking recorded paths. If uninstalling, exit, remove any enabled startup shortcut in Protection, then remove only the program folder and app shortcuts. Keep the data folder and recovery files until you have reviewed them.

## Reinstall and build

To reinstall, exit BitWise from the tray and run the downloaded **BitWiseVideo.exe**. It installs a copy of itself under `%LOCALAPPDATA%\Programs\BitWise Video`, adds Desktop and Start menu shortcuts, and leaves conversion history and settings in place. The installed copy opens the app.

Fallback locations are ffmpeg.exe and ffprobe.exe under C:\Program Files\Lian-Li\L-Connect 3\x64 and FFmpeg with VMAF under C:\Program Files\File Converter. Updates to those programs may affect BitWise. For a portable setup supply trusted ffmpeg.exe, ffprobe.exe and a VMAF-enabled FFmpeg named vmaf.exe under tools beside the installed executable. Encoding needs libsvtav1, libx265, libopus, AAC and optional hardware encoders for the installed GPU. No third-party media binaries are redistributed.

Build with stable Rust on Windows x64 using `cargo build --release --locked`. The resulting `target\release\BitWiseVideo.exe` is the complete installer and application. Run cargo test --locked for unit tests including a disposable text-file recycling test. After exiting the app from the tray, BitWiseVideo.exe --check runs synthetic conversions and a benchmark, writing check.txt under the data folder. The test can defer for game or resource protection. It uses deliberately permissive quality thresholds to test code paths. These are not recommended library settings.



## Library and folder presets

**Convert → Codec** sits between Preset and Speed. Choose AV1 or H.265 for the active video, waiting conversions and new manual jobs. A different codec restarts the active clip. Selecting its existing codec keeps progress and updates the rest of the queue. Folder defaults stay independent.

**Convert → Speed** changes encoder speed. Your choice applies to the active video, all waiting conversions and new manual jobs. Choosing a different speed restarts the active video. Choosing its current speed updates the queue without losing progress. Watched folders retain their defaults for future arrivals.

**Job queue → Speed** changes all waiting video conversions. To change one waiting clip, use its preset, codec or speed dropdown in Grid or List. In Grid, the codec is in the upper right of the thumbnail. These edits affect only that clip. Choose Fast, Balanced or Quality. Mixed means waiting clips have different speeds. Individual edits leave the current encode, other clips and folder defaults alone.

**Watch folders** shows the number of waiting conversions affected by each rule. Check the assigned preset and speed in either Job queue view. Use the codec dropdown between preset and speed to choose AV1 or H.265. Changing any of these three settings updates that setting for all waiting conversions from the folder, including manually added clips, and for future arrivals. Running and completed clips stay unchanged. Recursive rules include subfolders, with the closest matching watch rule taking precedence.

Library displays completed video conversions from local history and opens the output at its saved path. No extra copies are created. Grid and List show the newest videos first. BitWise embeds the 64-bit VLC 3 runtime in its Library. Click **Open video**, drop a local video onto BitWise, choose a Library clip or click **Play** in History. Windows **Open with** also accepts the installed BitWiseVideo.exe, even when it is already running. Opening a file for playback does not queue it or change Windows file associations. Click the timeline to seek, press Space to pause or resume, M to mute and Esc to close the player.

**Export** beside Mute saves a separate full-length copy of the playing file. Choose a new name and location. The app keeps the original file format, quality and audio tracks and never overwrites an existing file. Copies saved into a watched folder are excluded from automatic conversion.

Add folder prompts for a preset for that batch. Watch folder stores its own preset for incoming clips. Change it from the dropdown on that folder’s row. Selecting a folder preset leaves the folder’s codec, audio and original-file handling unchanged.

## Local clip review and editing

**Trim & Montage** includes a quiet-parts tool with 1.5×, 2× and 4× speeds. It keeps detected action and recorded markers at normal speed with one second of padding on each side. Exports preserve the original and retime audio.

**Settings → AI review → Reanalyze** refreshes eligible clips using the current model and prompt. Existing reviews remain visible while processing. Clip Review separates banner-confirmed awards from other HUD notices. Hover over the player timeline for a frame preview and event labels.

## License


The [PlasticBuild Source-Available License 1.0](LICENSE) permits free personal and internal business use. You may share original or modified versions for free with corresponding source, attribution and the same license. Selling either version, including in a paid bundle, requires separate written permission. Third-party materials retain their own terms.
