use super::*;
pub fn game_title(p: &str) -> Option<&'static str> {
    let file = name(p);
    if let Some(title) = known_game(&file) {
        return Some(title);
    }
    if file.contains("__") || category(&file) != "General" {
        return None;
    }
    Path::new(p)
        .ancestors()
        .skip(1)
        .filter_map(|a| a.file_name()?.to_str())
        .find_map(known_game)
}
fn known_game(label: &str) -> Option<&'static str> {
    let lower = label.to_ascii_lowercase();
    let id = lower
        .split("__")
        .next()?
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>();
    if id.contains("battlefield6") || id.starts_with("bf6") {
        Some("Battlefield 6")
    } else if id.contains("battlefield2042") {
        Some("Battlefield 2042")
    } else if id.contains("battlefield") {
        Some("Battlefield")
    } else if id.contains("warzone") {
        Some("Warzone")
    } else if id.contains("callofduty")
        || id.contains("modernwarfare")
        || id.contains("blackops")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|s| s == "cod")
    {
        Some("Call of Duty")
    } else if id.contains("wardogs") {
        Some("WARDOGS")
    } else {
        None
    }
}
pub fn classify(p: &str) -> &'static str {
    let file = name(p);
    if let Some(game) = known_game(&file) {
        return game;
    }
    let kind = category(&file);
    if kind != "General" {
        return kind;
    }
    if file.contains("__") {
        return "Gameplay";
    }
    for parent in Path::new(p)
        .ancestors()
        .skip(1)
        .filter_map(|a| a.file_name()?.to_str())
    {
        if let Some(game) = known_game(parent) {
            return game;
        }
        let kind = category(parent);
        if kind != "General" {
            return kind;
        }
    }
    "General"
}
fn category(p: &str) -> &'static str {
    let l = p.to_lowercase().replace(['-', '_'], " ");
    for (keys, kind) in [
        (
            &["call of duty", "warzone", "modern warfare", "black ops"][..],
            "Call of Duty",
        ),
        (
            &["counter strike", "valorant", "apex legends", "fortnite"],
            "Competitive FPS",
        ),
        (
            &[
                "steelseries moments",
                "shadowplay",
                "nvidia highlights",
                "xbox game",
                "gameplay",
                "minecraft",
            ],
            "Gameplay",
        ),
        (
            &["obs studio", "obs recording", "screen recording", "discord"],
            "Screen capture",
        ),
        (&["gopro", "gopr"], "Camera"),
    ] {
        if keys.iter().any(|k| l.contains(k)) {
            return kind;
        }
    }
    "General"
}
pub fn hud(p: &str, t: &str, s: f64, u: f64, filter: &str) -> R<(f64, f64)> {
    let mut f = String::new();
    for (i, n) in ["x", "y"].iter().enumerate() {
        f+=&format!("[{i}:v]scale=out_range=limited,format=yuv420p10le,setpts=PTS-STARTPTS,split=2[{n}a][{n}b];[{n}a]crop=iw:ih/4:0:0[{n}t];[{n}b]crop=iw:ih/4:0:ih-oh[{n}d];[{n}t][{n}d]vstack[{n}];");
    }
    f = f.replace("[0:v]", &format!("[0:v]{filter}"));
    f += "[x][y]ssim=shortest=1[out]";
    let log = run(
        2,
        &[
            "-ss",
            &s.to_string(),
            "-t",
            "1",
            "-i",
            p,
            "-ss",
            &u.to_string(),
            "-t",
            "1",
            "-i",
            t,
            "-filter_complex",
            &f,
            "-map",
            "[out]",
            "-f",
            "null",
            "-",
        ],
    )?;
    let field = |key: &str| -> R<f64> {
        Ok(log
            .rsplit_once(key)
            .ok_or("Missing HUD metric")?
            .1
            .split_whitespace()
            .next()
            .ok_or("Invalid metric")?
            .parse()?)
    };
    Ok((field("All:")?, field("Y:")?))
}
pub fn tune(o: &Opt, p: &str, m: &Value, base: u32) -> u32 {
    if o.profile == 6 {
        return base;
    }
    let mut rate = base;
    let kind = classify(p);
    if o.adaptive {
        let s = state().lock().unwrap();
        let prior: Vec<_> =
            s.d.jobs
                .iter()
                .rev()
                .filter(|j| {
                    done(j)
                        && j.opt.quality == o.quality
                        && classify(&j.path) == kind
                        && j.score > 0.
                        && j.opt.profile == o.profile
                })
                .take(8)
                .collect();
        if prior.len() >= 2 {
            let margin = prior
                .iter()
                .map(|j| j.score - o.quality as f64)
                .sum::<f64>()
                / prior.len() as f64;
            rate = (base as f64
                * if margin > 3. {
                    0.85
                } else if margin < 1. {
                    1.1
                } else {
                    1.
                }) as u32
        }
    }
    if let Ok(v) = video(m) {
        if let Some(r) = v["bit_rate"].as_str().and_then(|x| x.parse::<u64>().ok()) {
            rate = rate.min((r as f64 * 0.00066) as u32)
        }
    }
    rate.max(200)
}
pub fn audio_bytes(m: &Value) -> u64 {
    m["streams"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["codec_type"] == "audio")
        .filter_map(|x| x["bit_rate"].as_str()?.parse::<u64>().ok())
        .sum::<u64>()
        * (duration(m).unwrap_or_default() * 100.) as u64
        / 800
}

pub fn temperature() -> Option<u32> {
    let smi = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\nvidia-smi.exe");
    Command::new(smi)
        .args([
            "--query-gpu=temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .and_then(|v| {
            String::from_utf8_lossy(&v.stdout)
                .lines()
                .filter_map(|s| s.trim().parse().ok())
                .max()
        })
}
pub fn hardware() -> String {
    let mut result = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    unsafe {
        let mut a: DISPLAY_DEVICEW = zeroed();
        a.cb = std::mem::size_of_val(&a) as _;
        for i in 0..32 {
            if EnumDisplayDevicesW(null(), i, &mut a, 0) == 0 {
                break;
            }
            let gpu = str16(&a.DeviceString);
            if !result.contains(&gpu) {
                result.push_str(" / ");
                result.push_str(&gpu)
            }
        }
    }
    result
}
pub fn stats(d: &Data) -> String {
    let mut by = std::collections::BTreeMap::<String, (usize, u64)>::new();
    let (
        mut total,
        mut after,
        mut aud,
        mut wall,
        mut passed,
        mut sum,
        mut held,
        mut month,
        mut week,
        mut day,
        mut count,
    ) = (
        0u64, 0u64, 0i64, 0u64, 0usize, 0f64, 0u64, 0u64, 0u64, 0u64, 0usize,
    );
    for j in &d.jobs {
        if !done(j) {
            continue;
        }
        count += 1;
        wall += j.elapsed;
        aud += j.audio_delta;
        total += j.before;
        after += j.after;
        if !j.backup.is_empty() {
            held += j.before
        }
        if j.score > 0. {
            passed += 1;
            sum += j.score
        }
        let delta = j.before - j.after;
        let age = now().saturating_sub(j.time);
        if age <= 86400 {
            day += delta
        }
        if age <= 604800 {
            week += delta
        }
        if age <= 2592000 {
            month += delta
        }
        for k in [
            format!("Codec   {}", j.codec),
            format!("Category   {}", classify(&j.path)),
            format!(
                "Folder   {}",
                Path::new(&j.path)
                    .parent()
                    .unwrap_or(Path::new(""))
                    .display()
            ),
        ] {
            let row = by.entry(k).or_default();
            row.0 += 1;
            row.1 += delta
        }
    }
    let energy = wall as f64 * d.watts as f64 / 3600000.;
    let mut r=format!("BITWISE VIDEO    /    LIFETIME REPORT\n\n{} exports    {} to {}   ({:.1}% smaller)\n24 hours   {}    7 days   {}    30 days   {}\nEstimated audio reduction   {}{}\nMean final VMAF   {:.2}   /   {} videos scored\nConversion elapsed time   {:.2} h   /   approximately {:.3} kWh at {} W including pauses\nSkipped or interrupted   {}\nOriginals in recovery   {}\nEstimated next 30 days of output reduction at recent pace   {}\n\n",count,size(total),size(after),100.*(total-after)as f64/total.max(1)as f64,size(day),size(week),size(month),if aud<0{"-"}else{""},size(aud.unsigned_abs()),sum/passed.max(1)as f64,passed,wall as f64/3600.,energy,d.watts,d.jobs.iter().filter(|j|matches!(j.status.as_str(),"Skipped"|"Interrupted"|"Stopped")).count(),size(held),size(month));
    let mut forecasts = std::collections::BTreeMap::new();
    for j in d
        .jobs
        .iter()
        .rev()
        .filter(|j| j.status == "Analyzed" && j.predicted > 0)
    {
        forecasts.entry(&j.key).or_insert(j);
    }
    let saving: u64 = forecasts
        .values()
        .map(|j| j.before.saturating_sub(j.predicted))
        .sum();
    r+=&format!("Dry run / latest passing analysis per source version   {} clips   ~{} potential reduction including audio\n\n",forecasts.len(),size(saving));
    for (k, (n, b)) in by {
        r += &format!("{k}    {n} exports   {} smaller\n", size(b))
    }
    r+="\nFree-space runway based on the last 30 days of completed exports. Assumes only final exports are kept and the same monthly rate continues.\n";
    let mut drives = HashMap::new();
    for j in d
        .jobs
        .iter()
        .filter(|j| done(j) && now().saturating_sub(j.time) < 2592000)
    {
        if let Some(root) = j.output.get(0..3) {
            if root.ends_with(":\\") {
                *drives.entry(root).or_insert(0u64) += j.after
            }
        }
    }
    for (drive, bytes) in drives {
        let mut free = 0;
        if unsafe { GetDiskFreeSpaceExW(w(drive).as_ptr(), &mut free, null_mut(), null_mut()) } != 0
        {
            r += &format!(
                "{drive}    {} free now    ~{:.0} days\n",
                size(free),
                30. * free as f64 / bytes.max(1) as f64
            )
        }
    }
    r+="\nSize differences are logical file lengths. No claim of disk reclamation while originals may remain. Audio is estimated from reported track bitrates.\n";
    r
}
pub fn doc(n: &str, t: &str) -> R<()> {
    let path = home().join(n);
    fs::write(&path, t)?;
    Command::new("notepad.exe").arg(&path).spawn()?;
    Ok(())
}
pub fn fingerprint(p: &str) -> R<Vec<u64>> {
    let tmp = Temp(
        home()
            .join(format!("frames-{}-{}.gray", std::process::id(), now()))
            .to_string_lossy()
            .into(),
    );
    run(
        0,
        &[
            "-i",
            p,
            "-an",
            "-vf",
            "fps=1,scale=9:8,format=gray",
            "-frames:v",
            "900",
            "-f",
            "rawvideo",
            &tmp.0,
        ],
    )?;
    let b = fs::read(&tmp.0)?;
    Ok(b.chunks_exact(72)
        .map(|a| {
            let mut bits = 0u64;
            for row in a.chunks_exact(9) {
                for pair in row.windows(2) {
                    bits = (bits << 1) | ((pair[0] > pair[1]) as u64)
                }
            }
            bits
        })
        .collect())
}
pub fn overlap(a: &[u64], b: &[u64]) -> (usize, usize, usize) {
    let mut best = (0, 0, 0);
    for shift in -(b.len() as i32)..a.len() as i32 {
        let x = shift.max(0) as usize;
        let y = (-shift).max(0) as usize;
        let mut len = 0;
        for k in 0..(a.len() - x).min(b.len() - y) {
            if (a[x + k] ^ b[y + k]).count_ones() <= 10 && a[x + k].count_ones() > 5 {
                len += 1;
                if len > best.0 {
                    best = (len, x + k + 1 - len, y + k + 1 - len)
                }
            } else {
                len = 0
            }
        }
    }
    best
}
pub fn replays(paths: Vec<String>) -> R<()> {
    let mut all = Vec::<(String, Vec<u64>)>::new();
    let mut report = String::from(
        "Possible replay overlaps, sampled at 1 fps. Review before editing. No files changed.\n",
    );
    for (i, p) in paths.iter().enumerate() {
        stage(format!("Replay scan   {} / {}", i + 1, paths.len()));
        let frames = fingerprint(p)?;
        for (prev, other) in &all {
            wait()?;
            let (n, x, y) = overlap(other, &frames);
            if n >= 5 {
                report += &format!("\n~{n}s shared\n{x}s    {prev}\n{y}s    {p}\n");
            }
        }
        all.push((p.clone(), frames))
    }
    doc("Replay matches.txt", &report)
}
pub fn bench() -> R<String> {
    let f = Temp(
        home()
            .join(format!("bench-{}-{}.mp4", std::process::id(), now()))
            .to_string_lossy()
            .into(),
    );
    run(
        0,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=60",
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "10",
            &f.0,
        ],
    )?;
    let mut out = format!(
        "Local benchmark   /   720p60   /   2 seconds, 3000 kbps target\n{}\n",
        hardware()
    );
    let depth = state().lock().unwrap().d.opt.depth;
    #[cfg(target_arch = "x86_64")]
    {
        let vector = if std::is_x86_feature_detected!("avx512f") {
            "AVX-512F"
        } else if std::is_x86_feature_detected!("avx2") {
            "AVX2"
        } else if std::is_x86_feature_detected!("avx") {
            "AVX"
        } else {
            "SSE2"
        };
        out += &format!(
            "CPU capabilities   /   {vector}   /   {} logical processors available\n",
            thread::available_parallelism().map_or(1, |n| n.get())
        );
    }
    out += "AV1 uses SVT-AV1 on the CPU. The encoder selects compatible instructions at runtime.\n";
    out += &format!(
        "Testing {depth}-bit output. GPU modes require a verified sample at this depth.\n"
    );
    let mut mask = 0u32;
    let mut scores = vec![];
    for (i, speed) in (1..CODECS.len()).map(|i| (i, 1)).chain([(1, 0), (2, 0)]) {
        wait()?;
        let label = format!(
            "{} {}",
            CODECS[i],
            if speed == 0 { "Fast" } else { "Balanced" }
        );
        stage(format!("Benchmarking {label}"));
        let t = Temp(format!("{}.{}-{}.mp4", f.0, i, speed));
        let opt = Opt {
            depth,
            speed,
            ..Default::default()
        };
        let result = (|| -> R<(f64, f64, u64)> {
            let start = Instant::now();
            encode(&f.0, &t.0, &opt, i, 3000, false, None)?;
            let elapsed = start.elapsed().as_secs_f64();
            let meta = probe(&t.0, true)?;
            let v = video(&meta)?;
            if v["nb_read_frames"] != "120" || !matches_output(v, i, depth) {
                return Err("Unexpected output format or frames".into());
            }
            let q = score(&f.0, &t.0, 0.5, 0.5)?;
            Ok((elapsed, q, fs::metadata(&t.0)?.len()))
        })();
        match result {
            Ok((secs, q, bytes)) => {
                if i >= 3 {
                    mask |= hardware_bit(i, depth);
                }
                out += &format!(
                    "{label}    {:.1} fps   {q:.2} VMAF   {}\n",
                    120. / secs,
                    size(bytes)
                );
                scores.push((label, secs, q, bytes));
            }
            Err(e) => {
                out += &format!(
                    "{label} unavailable: {}\n",
                    e.to_string()
                        .lines()
                        .next()
                        .unwrap_or("test failed")
                        .chars()
                        .take(100)
                        .collect::<String>()
                );
            }
        }
    }
    wait()?;
    if let Some(b) = scores.iter().filter(|x| x.2 >= 90.).min_by_key(|x| x.3) {
        out += &format!("Smallest synthetic result at VMAF 90+   {}\n", b.0)
    }
    if let Some(b) = scores.iter().min_by(|x, y| x.1.total_cmp(&y.1)) {
        out += &format!("Fastest   {}\n", b.0)
    }
    {
        let mut s = state().lock().unwrap();
        let depth_mask = (3..CODECS.len()).fold(0, |a, i| a | hardware_bit(i, depth));
        s.d.encoders = (s.d.encoders & !depth_mask) | mask | 1;
    }
    fs::write(home().join("Benchmark.txt"), &out)?;
    Ok(out)
}
pub fn release_old() {
    let pending: Vec<_> = {
        let s = state().lock().unwrap();
        s.d.jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| {
                j.status == "Replaced"
                    && !j.backup.is_empty()
                    && j.opt.retain > 0
                    && now().saturating_sub(j.time) >= j.opt.retain as u64 * 86400
            })
            .map(|(i, j)| (i, j.clone()))
            .collect()
    };
    for (i, j) in pending {
        if blocked() || EXIT.load(SeqCst) {
            return;
        }
        if j.backup != format!("{}.bitwise-recovery-{}.bak", j.path, j.checksum)
            || j.output != Path::new(&j.path).with_extension("mp4").to_string_lossy()
        {
            continue;
        }
        let open = |p: &str, share| {
            std::os::windows::fs::OpenOptionsExt::share_mode(
                fs::OpenOptions::new().read(true),
                share,
            )
            .open(p)
        };
        if let (Ok(_a), Ok(_b)) = (open(&j.output, 1), open(&j.backup, 5)) {
            if hash(&j.output).ok().as_ref() == Some(&j.newhash)
                && hash(&j.backup).ok().as_ref() == Some(&j.checksum)
                && !blocked()
                && recycle(&j.backup).is_ok()
            {
                let mut s = state().lock().unwrap();
                s.d.jobs[i].backup.clear();
                save(&mut s)
            }
        }
    }
}

pub fn fidelity(p: &str, t: &str, s: f64, adapt: &str) -> R<String> {
    let filter=&format!("[0:v]{adapt}scale=out_range=limited,format=yuv420p10le,setpts=PTS-STARTPTS,split[r][x];[1:v]scale=out_range=limited,format=yuv420p10le,setpts=PTS-STARTPTS,split[a][y];[a][r]ssim=shortest=1[u];[y][x]psnr=shortest=1[v]");
    let log = run(
        2,
        &[
            "-ss",
            &s.to_string(),
            "-t",
            "1",
            "-i",
            p,
            "-ss",
            &s.to_string(),
            "-t",
            "1",
            "-i",
            t,
            "-filter_complex",
            filter,
            "-map",
            "[u]",
            "-map",
            "[v]",
            "-f",
            "null",
            "-",
        ],
    )?;
    let metric = |tag: &str| {
        log.rsplit_once(tag)
            .and_then(|(_, v)| v.split_whitespace().next())
            .unwrap_or("n/a")
    };
    Ok(format!(
        "Reference sample at {s:.2}s   SSIM {}   PSNR {} dB\n",
        metric("All:"),
        metric("average:")
    ))
}
pub fn motion(p: &str, times: &mut [f64], fps: f64, secs: f64) -> R<()> {
    if times.len() < 2 || secs > 300. || secs < 6. {
        return Ok(());
    }
    let path = Temp(
        home()
            .join(format!("motion-{}-{}.bin", std::process::id(), now()))
            .to_string_lossy()
            .into(),
    );
    run(
        0,
        &[
            "-skip_frame",
            "nokey",
            "-i",
            p,
            "-an",
            "-vf",
            "scale=32:18,format=gray",
            "-fps_mode",
            "passthrough",
            "-frames:v",
            "240",
            "-f",
            "rawvideo",
            &path.0,
        ],
    )?;
    let b = fs::read(&path.0)?;
    let frames: Vec<_> = b.chunks_exact(576).collect();
    if frames.len() < 5 {
        return Ok(());
    }
    let mut best = 0;
    let mut k = 1;
    for i in 1..frames.len() {
        let diff = frames[i]
            .iter()
            .zip(frames[i - 1])
            .map(|(a, b)| a.abs_diff(*b) as usize)
            .sum::<usize>();
        if diff > best {
            best = diff;
            k = i
        }
    }
    let time = ((k as f64 - 0.5) * secs / frames.len() as f64 - 0.5).clamp(0., secs - 1.);
    if let Some(t) = times
        .iter_mut()
        .min_by(|a, b| (**a - time).abs().total_cmp(&(**b - time).abs()))
    {
        *t = (time * fps.max(1.)).round() / fps.max(1.)
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_names() {
        assert_eq!(classify("Call-of-Duty__example.mp4"), "Call of Duty");
        assert_eq!(classify("holiday.MOV"), "General");
        let bf = r"C:\Videos\Call of Duty\Battlefield™-6__2026-12-28__00-34-17.mp4";
        assert_eq!(classify(bf), "Battlefield 6");
        assert_eq!(gun::profile(bf), Some(true));
        assert_eq!(
            classify(r"C:\Battlefield 6\Call-of-Duty__example.mp4"),
            "Call of Duty"
        );
        assert_eq!(classify(r"C:\Call of Duty\WARDOGS__example.mp4"), "WARDOGS");
        assert_eq!(classify(r"C:\Call of Duty\clip.mp4"), "Call of Duty");
    }
    #[test]
    fn offsets() {
        let a = [
            0x55555555, 0x11111111, 0x33333333, 0x44444444, 0x88888888, 0x77777777,
        ];
        assert_eq!(overlap(&a, &a[1..]).0, 5);
        assert_eq!(overlap(&[0; 20], &[0; 30]).0, 0)
    }
    #[test]
    fn empty_report() {
        let s = stats(&Data::default());
        assert!(s.contains("0 exports"));
        assert!(!s.contains("NaN"))
    }
    #[test]
    fn profile_limit() {
        let o = Opt {
            adaptive: false,
            ..Default::default()
        };
        let m = serde_json::json!({"streams":[{"codec_type":"video","bit_rate":"5000000"}]});
        assert_eq!(tune(&o, "test", &m, 7200), 3300)
    }
}

pub fn isolated_watch() -> R<String> {
    let dir = home().join(format!("watch-fixture-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir
        .join("Call-of-Duty-fixture.mp4")
        .to_string_lossy()
        .to_string();
    let opt = Opt {
        profile: 6,
        quality: 60,
        codec: 1,
        rate: 1200,
        samples: 1,
        ..Default::default()
    };
    let mut s = state().lock().unwrap();
    s.d.rules.push(Rule {
        path: dir.to_string_lossy().into(),
        opt,
        enabled: true,
    });
    drop(s);
    let _probe = Temp(path.clone());
    run(
        0,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30",
            "-t",
            "6",
            "-c:v",
            "libx264",
            "-crf",
            "8",
            &path,
        ],
    )?;
    let before = hash(&path)?;
    thread::spawn(worker);
    thread::spawn(watch);
    for _ in 0..300 {
        thread::sleep(Duration::from_secs(1));
        let item = state().lock().unwrap().d.jobs.first().cloned();
        if let Some(j) = item {
            if matches!(j.status.as_str(), "Running" | "Queued") {
                continue;
            }
            if j.status != "Saved" || !j.watched || hash(&path)? != before {
                return Err(format!("Watcher test failed: {} {}", j.status, j.note).into());
            }
            let f1 = fingerprint(&path)?;
            let f2 = fingerprint(&j.output)?;
            let matched = overlap(&f1, &f2);
            studio::load_preview(&[path.clone(), j.output.clone()])?;
            studio::unload();
            let output = Temp(j.output);
            if state().lock().unwrap().d.jobs.len() != 1 {
                return Err("Unexpected repeated job".into());
            }
            drop(output);
            drop(_probe);
            fs::remove_dir(&dir)?;
            return Ok(format!("Watched export verified, original unchanged, one queued job. Paired preview verified. Replay match {} s.\n{}",matched.0,j.note));
        }
    }
    Err("Watcher timed out".into())
}
