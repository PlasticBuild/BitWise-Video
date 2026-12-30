use super::*;

const HZ: usize = 6;
const PIXELS: usize = 64 * 36;
const MIN: usize = 3 * HZ;

fn motion(mut out: std::process::ChildStdout) -> std::io::Result<Vec<u8>> {
    let mut prev = [0u8; PIXELS];
    let mut frame = prev;
    let mut changes = Vec::new();
    while out.read(&mut frame[..1])? != 0 {
        out.read_exact(&mut frame[1..])?;
        let delta = prev
            .iter()
            .zip(frame)
            .map(|(&a, b)| a.abs_diff(b) as usize)
            .sum::<usize>();
        changes.push((!changes.is_empty() && delta >= 4 * PIXELS) as u8);
        prev = frame;
    }
    Ok(changes)
}

pub(super) fn quiet(changes: &[u8], events: &[(i64, String)], length: f64) -> Vec<(f64, f64)> {
    let mut protected = vec![false; changes.len()];
    let mut protect = |lo: usize, hi: usize| {
        let end = hi.saturating_add(HZ + 1).min(changes.len());
        let start = lo.saturating_sub(HZ).min(end);
        protected[start..end].fill(true);
    };
    for (i, &active) in changes.iter().enumerate() {
        if active != 0 {
            protect(i.saturating_sub(1), i);
        }
    }
    for (ms, _) in events {
        let tick = (*ms).max(0).saturating_mul(HZ as i64) / 1000;
        protect(tick as usize, tick as usize);
    }
    let mut ranges = vec![];
    let mut start = 0;
    for i in 0..=changes.len() {
        if i == changes.len() || protected[i] {
            if i >= start + MIN {
                let a = start as f64 / HZ as f64;
                let b = if i == changes.len() {
                    length
                } else {
                    i as f64 / HZ as f64
                };
                if b - a >= 3. {
                    ranges.push((a, b));
                }
            }
            start = i + 1;
        }
    }
    ranges
}

pub(super) fn export(
    path: &str,
    out: &str,
    length: f64,
    tracks: usize,
    rate: f64,
    stream: &Value,
) -> R<f64> {
    let (num, den) = ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .find_map(|key| {
            let (a, b) = stream[*key].as_str()?.split_once('/')?;
            let (n, d) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
            (d > 0 && (1.0..=240.0).contains(&(n as f64 / d as f64))).then_some((n, d))
        })
        .ok_or("Unsupported source frame rate.")?;
    stage("Finding quiet stretches");
    let changes = run_media(
        0,
        &[
            "-xerror",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-i",
            path,
            "-map",
            "0:v:0",
            "-an",
            "-vf",
            "fps=6,scale=64:36:flags=fast_bilinear,format=gray",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        false,
        Some(motion),
    )?;
    if (changes.len() as f64 / HZ as f64 - length).abs() > 0.4 {
        return Err("Incomplete motion scan.".into());
    }
    let ranges = quiet(&changes, &review::events(path), length);
    if ranges.is_empty() {
        return Err(
            "No quiet stretches of at least 3 seconds after padding. No copy created.".into(),
        );
    }
    if ranges.len() > 100 || tracks > 16 {
        return Err("Too many transitions or audio tracks. Trim a shorter section first.".into());
    }
    let mut parts = vec![];
    let mut last = 0.;
    let mut expr = String::from("PTS-STARTPTS");
    for (a, b) in ranges {
        if a > last {
            parts.push((last, a, 1.));
        }
        parts.push((a, b, rate));
        expr.push_str(&format!(
            "-clip((PTS-STARTPTS)*TB-{a},0,{})*{}/TB",
            b - a,
            1. - 1. / rate
        ));
        last = b;
    }
    if last < length {
        parts.push((last, length, 1.));
    }
    let duration = parts.iter().map(|(a, b, r)| (b - a) / r).sum::<f64>();
    let mut graph = format!("[0:v:0]setpts='{expr}',fps={num}/{den}[v]");
    let mut maps = vec!["[v]".to_owned()];
    for t in 0..tracks {
        graph.push_str(&format!(
            ";[0:a:{t}]aresample=async=1:first_pts=0,apad=whole_dur={length},asplit={}",
            parts.len()
        ));
        for i in 0..parts.len() {
            graph.push_str(&format!("[a{t}_{i}]"));
        }
        for (i, (a, b, r)) in parts.iter().enumerate() {
            let tempo = if *r == 4. {
                ",atempo=2,atempo=2"
            } else if *r == 2. {
                ",atempo=2"
            } else if *r == 1.5 {
                ",atempo=1.5"
            } else {
                ""
            };
            let len = (b - a) / r;
            graph.push_str(&format!(";[a{t}_{i}]atrim=start={a}:end={b},asetpts=PTS-STARTPTS{tempo},apad=whole_dur={len},atrim=duration={len}[p{t}_{i}]"));
        }
        graph.push(';');
        for i in 0..parts.len() {
            graph.push_str(&format!("[p{t}_{i}]"));
        }
        graph.push_str(&format!("concat=n={}:v=0:a=1[out{t}]", parts.len()));
        maps.push(format!("[out{t}]"));
    }
    let script = Path::new(out).with_file_name("speed.ffgraph");
    fs::write(&script, graph)?;
    let mut args = vec![
        "-xerror",
        "-threads",
        "2",
        "-filter_complex_threads",
        "2",
        "-i",
        path,
        "-filter_complex_script",
        script.to_str().ok_or("Invalid filter path")?,
    ];
    for m in &maps {
        args.extend(["-map", m.as_str()]);
    }
    let seconds = duration.to_string();
    args.extend([
        "-t",
        &seconds,
        "-c:v",
        "libx264",
        "-crf",
        "18",
        "-preset",
        "veryfast",
        "-threads",
        "3",
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        "-movflags",
        "+faststart",
        out,
    ]);
    stage("Speeding up quiet stretches");
    let result = run(0, &args);
    let _ = fs::remove_file(script);
    result?;
    Ok(duration)
}
